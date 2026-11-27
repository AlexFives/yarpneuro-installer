#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::path::Path;
use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Stdio},
};

use serde_json::{Map, Value, json};
use uuid::Uuid;

#[cfg(windows)]
use super::credentials::suppress_console_window;
use super::credentials::{
    Credentials, KeyKind, backup_files, home_dir, key_helper_paths, read_json_object,
    refuse_symlink, restore_files, with_rollback, write_helper, write_many_private,
};

const YARPNEURO_BASE_URL: &str = "https://neuro.tfcp.ru/anthropic";

pub fn configure(credentials: &Credentials, key: &str) -> Result<String, String> {
    if env::var_os("CLAUDE_USER_DATA_DIR").is_some_and(|value| !value.is_empty()) {
        return Err("у Claude Desktop задан нестандартный каталог данных; выберите профиль вручную в приложении".into());
    }
    ensure_closed()?;
    check_policy()?;

    let app_parent = app_config_dir()?;
    refuse_symlink(&app_parent)?;
    let app_dir = app_parent.join("Claude-3p");
    refuse_symlink(&app_dir)?;
    let library = app_dir.join("configLibrary");
    fs::create_dir_all(&library)
        .map_err(|_| "не удалось создать библиотеку профилей Claude Desktop".to_string())?;
    refuse_symlink(&app_dir)?;
    refuse_symlink(&library)?;

    let meta_path = library.join("_meta.json");
    let state_path = app_dir.join("claude_desktop_config.json");
    let marker_path = credentials.root.join("claude-profile-id");
    for path in [&meta_path, &state_path, &marker_path] {
        refuse_symlink(path)?;
    }
    let mut meta = read_json_object(&meta_path)?;
    let mut state = read_json_object(&state_path)?;
    if meta
        .get("hybridPointer")
        .is_some_and(|value| !value.is_null())
    {
        return Err("Claude Desktop управляется политикой или облачной конфигурацией".into());
    }

    let active = match meta.get("appliedId") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) if value.is_empty() => None,
        Some(Value::String(value)) => Some(
            Uuid::parse_str(value)
                .map_err(|_| {
                    "идентификатор активного профиля Claude Desktop повреждён".to_string()
                })?
                .to_string(),
        ),
        _ => {
            return Err(
                "идентификатор активного профиля Claude Desktop имеет неизвестный формат".into(),
            );
        }
    };
    let entries = read_entries(&meta)?;
    let marker = if marker_path.exists() {
        let bytes =
            fs::read(&marker_path).map_err(|_| "не удалось прочитать метку профиля".to_string())?;
        if bytes.len() > 128 {
            return Err("метка профиля Claude Desktop слишком велика".into());
        }
        String::from_utf8_lossy(&bytes).trim().to_owned()
    } else {
        String::new()
    };
    let current_is_yarpneuro = match active.as_deref() {
        Some(id) => {
            let path = library.join(format!("{id}.json"));
            if path.exists() {
                let current = read_json_object(&path)?;
                current.get("inferenceProvider").and_then(Value::as_str) == Some("gateway")
                    && current
                        .get("inferenceGatewayBaseUrl")
                        .and_then(Value::as_str)
                        .is_some_and(|url| url.trim_end_matches('/') == YARPNEURO_BASE_URL)
            } else {
                false
            }
        }
        None => false,
    };
    let reuse = active.as_ref().is_some_and(|id| {
        marker == *id
            && entries
                .iter()
                .any(|entry| entry.get("id").and_then(Value::as_str) == Some(id.as_str()))
            && library.join(format!("{id}.json")).is_file()
    });
    let profile_id = if reuse {
        active.clone().expect("reuse requires active profile")
    } else {
        Uuid::new_v4().to_string()
    };
    let profile_path = library.join(format!("{profile_id}.json"));
    refuse_symlink(&profile_path)?;
    if !reuse && profile_path.exists() {
        return Err("создаваемый файл профиля Claude Desktop уже существует".into());
    }

    let mut profile = match active {
        Some(id) => {
            let old_path = library.join(format!("{id}.json"));
            let value = read_json_object(&old_path).map_err(|_| {
                "не найден или повреждён активный профиль Claude Desktop".to_string()
            })?;
            if value
                .get("bootstrapUrl")
                .is_some_and(|url| !url.is_null() && url.as_str().is_none_or(|s| !s.is_empty()))
            {
                return Err("Claude Desktop использует bootstrap-конфигурацию; локальное переключение остановлено".into());
            }
            value
        }
        None => Map::new(),
    };
    for key in profile.keys().cloned().collect::<Vec<_>>() {
        if key == "enterpriseConfig"
            || key == "deploymentMode"
            || key == "inferenceProvider"
            || key == "inferenceModels"
            || key == "inferenceCustomHeaders"
            || key.starts_with("inferenceGateway")
            || key.starts_with("inferenceAnthropic")
            || key.starts_with("inferenceBedrock")
            || key.starts_with("inferenceVertex")
            || key.starts_with("inferenceFoundry")
            || key.starts_with("inferenceIdp")
            || key.starts_with("inferenceCredential")
        {
            profile.remove(&key);
        }
    }

    let (_, helper_path) = key_helper_paths(&credentials.root, KeyKind::ClaudeDesktop)?;
    let paths = [
        meta_path.clone(),
        state_path.clone(),
        profile_path.clone(),
        marker_path.clone(),
        credentials.key_path(KeyKind::ClaudeDesktop),
        helper_path.clone(),
    ];
    if !current_is_yarpneuro {
        backup_files(credentials, "claude-desktop", &paths)?;
    }
    let roots = [app_dir.clone(), credentials.root.clone()];
    with_rollback(credentials, &paths, &roots, || {
        credentials.store(KeyKind::ClaudeDesktop, key)?;
        let helper_content = if cfg!(target_os = "windows") {
            powershell_json_helper()
        } else {
            unix_json_helper()
        };
        write_helper(&helper_path, &helper_content)?;
        let helper = helper_path.to_string_lossy().into_owned();

        profile.insert("inferenceProvider".into(), json!("gateway"));
        profile.insert("inferenceGatewayBaseUrl".into(), json!(YARPNEURO_BASE_URL));
        profile.insert("inferenceGatewayAuthScheme".into(), json!("bearer"));
        profile.insert("inferenceCredentialKind".into(), json!("helper-script"));
        profile.insert("inferenceCredentialHelper".into(), json!(helper));
        if cfg!(target_os = "windows") {
            profile.insert("inferenceCredentialHelperWindows".into(), json!(helper));
        }
        profile.insert(
            "inferenceModels".into(),
            json!([
                {"name":super::CLAUDE_MODELS[0],"anthropicFamilyTier":"opus"},
                {"name":super::CLAUDE_MODELS[1],"anthropicFamilyTier":"sonnet"},
                {"name":super::CLAUDE_MODELS[2],"anthropicFamilyTier":"haiku"}
            ]),
        );

        let mut entries = entries;
        if reuse {
            for entry in &mut entries {
                if entry.get("id").and_then(Value::as_str) == Some(profile_id.as_str())
                    && entry.get("name").and_then(Value::as_str) == Some("Bifrost")
                {
                    entry["name"] = json!("YarpNeuro");
                }
            }
        } else {
            entries.push(json!({"id": profile_id, "name": "YarpNeuro"}));
        }
        meta.insert("entries".into(), Value::Array(entries));
        meta.insert("appliedId".into(), json!(profile_id));
        state.insert("deploymentMode".into(), json!("3p"));

        let writes = vec![
            (profile_path, json_bytes(&profile)?),
            (meta_path, json_bytes(&meta)?),
            (state_path, json_bytes(&state)?),
            (marker_path, format!("{profile_id}\n").into_bytes()),
        ];
        write_many_private(writes)?;
        Ok("локальный профиль YarpNeuro выбран; откройте Claude Desktop заново".into())
    })
}

pub fn restore(credentials: &Credentials) -> Result<String, String> {
    if env::var_os("CLAUDE_USER_DATA_DIR").is_some_and(|value| !value.is_empty()) {
        return Err("у Claude Desktop задан нестандартный каталог данных; выберите профиль вручную в приложении".into());
    }
    ensure_closed()?;
    check_policy()?;
    let app_dir = app_config_dir()?.join("Claude-3p");
    let allowed_roots = [app_dir, credentials.root.clone()];
    restore_files(
        credentials,
        "claude-desktop",
        "Claude Desktop",
        &allowed_roots,
    )?;
    Ok("предыдущая конфигурация Claude Desktop восстановлена".into())
}

pub(super) fn inspect_configuration() -> Result<(), String> {
    let app_dir = app_config_dir()?.join("Claude-3p");
    let library = app_dir.join("configLibrary");
    refuse_symlink(&app_dir)?;
    refuse_symlink(&library)?;
    let meta_path = library.join("_meta.json");
    let state_path = app_dir.join("claude_desktop_config.json");
    let meta = read_json_object(&meta_path)
        .map_err(|error| format!("{}: {error}", meta_path.display()))?;
    read_json_object(&state_path).map_err(|error| format!("{}: {error}", state_path.display()))?;
    if meta
        .get("hybridPointer")
        .is_some_and(|value| !value.is_null())
    {
        return Err("Claude Desktop управляется политикой или облачной конфигурацией.".into());
    }
    read_entries(&meta)?;
    match meta.get("appliedId") {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(id)) if id.is_empty() => Ok(()),
        Some(Value::String(id)) => {
            let id = Uuid::parse_str(id).map_err(|_| {
                "Идентификатор активного профиля Claude Desktop повреждён.".to_string()
            })?;
            let path = library.join(format!("{id}.json"));
            if !path.is_file() {
                return Err(format!("Не найден активный профиль {}", path.display()));
            }
            let profile =
                read_json_object(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            if profile.get("bootstrapUrl").is_some_and(|url| {
                !url.is_null() && url.as_str().is_none_or(|value| !value.is_empty())
            }) {
                return Err("Claude Desktop использует управляемую bootstrap-конфигурацию.".into());
            }
            Ok(())
        }
        _ => Err("Идентификатор активного профиля Claude Desktop имеет неизвестный формат.".into()),
    }
}

fn read_entries(meta: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let Some(value) = meta.get("entries") else {
        return Ok(Vec::new());
    };
    let entries = value
        .as_array()
        .ok_or_else(|| "список профилей Claude Desktop имеет неизвестный формат".to_string())?;
    for entry in entries {
        let id = entry.get("id").and_then(Value::as_str).ok_or_else(|| {
            "у одного из профилей Claude Desktop повреждён идентификатор".to_string()
        })?;
        Uuid::parse_str(id).map_err(|_| {
            "у одного из профилей Claude Desktop повреждён идентификатор".to_string()
        })?;
        if entry.get("name").and_then(Value::as_str).is_none() {
            return Err("у одного из профилей Claude Desktop отсутствует имя".into());
        }
    }
    Ok(entries.clone())
}

pub(super) fn app_config_dir() -> Result<PathBuf, String> {
    if cfg!(target_os = "windows") {
        return env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or_else(|| "не удалось определить LOCALAPPDATA".to_string());
    }
    let home = home_dir()?;
    if cfg!(target_os = "macos") {
        return Ok(home.join("Library").join("Application Support"));
    }
    let path = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    if !path.is_absolute() {
        return Err("XDG_CONFIG_HOME должен быть абсолютным путём".into());
    }
    Ok(path)
}

pub(super) fn ensure_closed() -> Result<(), String> {
    #[cfg(unix)]
    for name in ["Claude", "claude-desktop"] {
        let status = Command::new("pgrep")
            .args(["-x", name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| "не удалось проверить, закрыт ли Claude Desktop".to_string())?;
        match status.code() {
            Some(0) => {
                return Err(
                    "полностью закройте Claude Desktop, включая значок в системном трее".into(),
                );
            }
            Some(1) => (),
            _ => return Err("не удалось проверить процессы Claude Desktop".into()),
        }
    }
    #[cfg(windows)]
    for name in ["Claude.exe", "claude-desktop.exe"] {
        let mut command = Command::new("tasklist.exe");
        suppress_console_window(&mut command);
        let output = command
            .args(["/FI", &format!("IMAGENAME eq {name}"), "/FO", "CSV", "/NH"])
            .output()
            .map_err(|_| "не удалось проверить, закрыт ли Claude Desktop".to_string())?;
        let text = String::from_utf8_lossy(&output.stdout);
        if !output.status.success() {
            return Err("не удалось проверить процессы Claude Desktop".into());
        }
        if text
            .lines()
            .any(|line| line.starts_with(&format!("\"{name}\"")))
        {
            return Err(
                "полностью закройте Claude Desktop, включая значок в системном трее".into(),
            );
        }
    }
    Ok(())
}

pub(super) fn check_policy() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if path_exists_or_link(Path::new("/etc/claude-desktop/managed-settings.json")) {
        return Err("Claude Desktop управляется системной политикой; профиль не переключён".into());
    }
    #[cfg(target_os = "macos")]
    if path_exists_or_link(Path::new(
        "/Library/Managed Preferences/com.anthropic.claudefordesktop.plist",
    )) {
        return Err("Claude Desktop управляется системной политикой; профиль не переключён".into());
    }
    #[cfg(windows)]
    for key in [
        "HKLM\\SOFTWARE\\Policies\\Claude",
        "HKCU\\SOFTWARE\\Policies\\Claude",
    ] {
        let mut command = Command::new("reg.exe");
        suppress_console_window(&mut command);
        let output = command
            .args(["query", key])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| "не удалось проверить политики Claude Desktop".to_string())?;
        if output.success() {
            return Err(
                "Claude Desktop управляется системной политикой; профиль не переключён".into(),
            );
        }
    }
    Ok(())
}

fn json_bytes(value: &Map<String, Value>) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(&Value::Object(value.clone()))
        .map(|mut data| {
            data.push(b'\n');
            data
        })
        .map_err(|_| "не удалось подготовить JSON Claude Desktop".into())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn path_exists_or_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn unix_json_helper() -> String {
    format!(
        "#!/bin/sh\nset +x\ntask_dir=$(CDPATH='' cd \"$(dirname \"$0\")\" && pwd) || exit 1\nawk '{{ value=\"\"; for(i=1;i<=length($0);i++) {{ c=substr($0,i,1); if(c==\"\\\\\" || c==\"\\\"\") c=\"\\\\\" c; value=value c }} }} END {{ if(value==\"\")exit 1; printf \"{{\\\"token\\\":\\\"%s\\\",\\\"headers\\\":{{\\\"x-bf-vk\\\":\\\"%s\\\"}}}}\",value,value }}' \"$task_dir/{}\"\n",
        KeyKind::ClaudeDesktop.file_name()
    )
}

fn powershell_json_helper() -> String {
    format!(
        "$ErrorActionPreference = 'Stop'\n$keyPath = Join-Path $PSScriptRoot '{}'\n$key = [IO.File]::ReadAllText($keyPath).TrimEnd(\"`r`n\")\nif ([string]::IsNullOrEmpty($key)) {{ exit 1 }}\n[ordered]@{{ token = $key; headers = @{{ 'x-bf-vk' = $key }} }} | ConvertTo-Json -Compress\n",
        KeyKind::ClaudeDesktop.file_name()
    )
}
