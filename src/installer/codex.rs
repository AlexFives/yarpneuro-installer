use std::{
    cmp::Ordering,
    env, fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use uuid::Uuid;

use super::credentials::{
    Credentials, KeyKind, backup_files, ensure_directory, home_dir, key_helper_paths,
    refuse_symlink, restore_files, with_rollback, write_helper, write_private,
};

const GATEWAY_BASE_URL: &str = "https://neuro.tfcp.ru/v1";
const CHATGPT_CODEX_ENGINE_NOT_FOUND: &str = "Совместимый компонент Codex для ChatGPT Desktop не найден. Обновите ChatGPT Desktop или укажите путь через YARPNEURO_CODEX_EXECUTABLE.";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ModelType {
    Luna,
    Terra,
    Sol,
    Astra,
}

impl ModelType {
    const ALL: [Self; 4] = [Self::Luna, Self::Terra, Self::Sol, Self::Astra];

    fn index(self) -> usize {
        match self {
            Self::Luna => 0,
            Self::Terra => 1,
            Self::Sol => 2,
            Self::Astra => 3,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Luna => "Luna",
            Self::Terra => "Terra",
            Self::Sol => "Sol",
            Self::Astra => "Astra",
        }
    }
}

#[derive(Clone)]
struct Engine {
    path: PathBuf,
}

fn parse_model_slug(value: &str) -> Option<(ModelType, Vec<u64>)> {
    let slug = value.strip_prefix("openai/").unwrap_or(value);
    let slug = slug.strip_prefix("gpt-")?;
    let (version, model_type) = slug.rsplit_once('-')?;
    let model_type = match model_type {
        "luna" => ModelType::Luna,
        "terra" => ModelType::Terra,
        "sol" => ModelType::Sol,
        "astra" => ModelType::Astra,
        _ => return None,
    };
    let version: Vec<u64> = version
        .split('.')
        .map(|part| {
            if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            part.parse().ok()
        })
        .collect::<Option<_>>()?;
    if version.is_empty() {
        return None;
    }
    Some((model_type, version))
}

fn compare_versions(left: &[u64], right: &[u64]) -> Ordering {
    for index in 0..left.len().max(right.len()) {
        let left_part = left.get(index).copied().unwrap_or_default();
        let right_part = right.get(index).copied().unwrap_or_default();
        match left_part.cmp(&right_part) {
            Ordering::Equal => continue,
            ordering => return ordering,
        }
    }
    Ordering::Equal
}

pub(super) fn latest_openai_models(model_ids: &[String]) -> Result<Vec<String>, String> {
    let mut latest: [Option<(String, Vec<u64>)>; 4] = std::array::from_fn(|_| None);
    for model_id in model_ids.iter().filter(|id| id.starts_with("openai/")) {
        let Some((model_type, version)) = parse_model_slug(model_id) else {
            continue;
        };
        let current = &mut latest[model_type.index()];
        let is_newer = current
            .as_ref()
            .is_none_or(|(current_id, current_version)| {
                compare_versions(&version, current_version).is_gt()
                    || (compare_versions(&version, current_version).is_eq()
                        && model_id < current_id)
            });
        if is_newer {
            *current = Some((model_id.clone(), version));
        }
    }

    ModelType::ALL
        .into_iter()
        .enumerate()
        .map(|(index, model_type)| {
            latest[index]
                .as_ref()
                .map(|(model_id, _)| model_id.clone())
                .ok_or_else(|| {
                    format!(
                        "в ответе /models не найдена OpenAI-модель типа {}",
                        model_type.name()
                    )
                })
        })
        .collect()
}

pub fn configure(
    selection: super::TargetSelection,
    credentials: &Credentials,
    key: &str,
    executable: Option<&str>,
) -> Result<String, String> {
    check_environment()?;
    let codex_home = codex_home()?;
    ensure_directory(&codex_home, true)?;
    for name in ["config.toml", "auth.json"] {
        refuse_symlink(&codex_home.join(name))?;
    }

    let engine = if selection.codex_cli {
        resolve_cli_engine(executable)?
    } else {
        resolve_engine(executable)?
    };

    let temp = env::temp_dir().join(format!("yarpneuro-codex-{}", Uuid::new_v4().simple()));
    ensure_directory(&temp, true)?;
    let check_home = temp.join("check-home");
    let check_work = temp.join("check-work");
    ensure_directory(&check_home, true)?;
    ensure_directory(&check_work, true)?;

    let result = configure_with_engine(
        &engine,
        &codex_home,
        &check_home,
        &check_work,
        credentials,
        key,
    );
    let _ = fs::remove_dir_all(&temp);
    result
}

pub fn restore(credentials: &Credentials) -> Result<String, String> {
    let codex_home = codex_home()?;
    let allowed_roots = [codex_home, credentials.root.clone()];
    restore_files(credentials, "codex", "Codex", &allowed_roots)?;
    Ok("предыдущая конфигурация Codex восстановлена".into())
}

fn configure_with_engine(
    engine: &Engine,
    codex_home: &Path,
    check_home: &Path,
    check_work: &Path,
    credentials: &Credentials,
    key: &str,
) -> Result<String, String> {
    let mut server = Server::start(engine, codex_home, check_work)?;
    server.initialize()?;
    let initial = server.request("config/read", json!({}))?;
    let config = initial
        .get("config")
        .and_then(Value::as_object)
        .ok_or_else(|| "Codex вернул настройки в неподдерживаемом формате".to_string())?;

    let gateway_model_ids =
        super::gateway::fetch_models(key).map_err(|error| error.message().to_string())?;
    let requested = latest_openai_models(&gateway_model_ids)?;
    let model = requested
        .iter()
        .find(|model| parse_model_slug(model).is_some_and(|(kind, _)| kind == ModelType::Terra))
        .cloned()
        .ok_or_else(|| "в ответе /models не найдена OpenAI-модель типа Terra".to_string())?;

    let bundled_catalog = read_bundled_catalog(engine, check_home, check_work)?;
    let source_catalog = match config.get("model_catalog_json").and_then(Value::as_str) {
        Some(path) if !path.is_empty() => {
            let path = PathBuf::from(path);
            if !path.is_absolute() {
                return Err("путь к каталогу моделей Codex должен быть абсолютным".into());
            }
            let metadata = fs::metadata(&path)
                .map_err(|_| "не удалось прочитать текущий каталог моделей Codex".to_string())?;
            if !metadata.is_file() || metadata.len() > 16 * 1024 * 1024 {
                return Err(
                    "каталог моделей Codex имеет неподдерживаемый тип или слишком велик".into(),
                );
            }
            fs::read(&path)
                .map_err(|_| "не удалось прочитать текущий каталог моделей Codex".to_string())?
        }
        _ => bundled_catalog.clone(),
    };
    let catalog: Value = serde_json::from_slice(&source_catalog)
        .map_err(|_| "каталог моделей Codex содержит некорректный JSON".to_string())?;
    let bundled_catalog: Value = serde_json::from_slice(&bundled_catalog)
        .map_err(|_| "встроенный каталог моделей Codex содержит некорректный JSON".to_string())?;
    let (catalog, available_models) = configure_catalog(catalog, &bundled_catalog, &requested)?;
    let catalog_path = codex_home.join(format!(
        "yarpneuro-desktop-models-{}.json",
        Uuid::new_v4().simple()
    ));
    let (key_path, helper_path) = key_helper_paths(&credentials.root, KeyKind::Codex)?;
    let mut paths = vec![
        codex_home.join("config.toml"),
        catalog_path.clone(),
        key_path.clone(),
        helper_path.clone(),
    ];
    paths.extend(image_skill_file_paths(codex_home));
    if !is_yarpneuro_config(config) {
        backup_files(credentials, "codex", &paths)?;
    }
    let roots = [codex_home.to_path_buf(), credentials.root.clone()];
    with_rollback(credentials, &paths, &roots, || {
        credentials.store(KeyKind::Codex, key)?;
        write_private(
            &catalog_path,
            &serde_json::to_vec_pretty(&catalog)
                .map_err(|_| "не удалось подготовить каталог моделей".to_string())?,
        )?;

        let auth_command;
        let auth_args;
        if cfg!(target_os = "windows") {
            write_helper(
                &helper_path,
                "$ErrorActionPreference = 'Stop'\n$keyPath = Join-Path $PSScriptRoot 'chatgpt-gateway-key'\n[Console]::Out.Write([IO.File]::ReadAllText($keyPath))\n",
            )?;
            let windows = env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
            auth_command = PathBuf::from(windows)
                .join("System32")
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe")
                .to_string_lossy()
                .into_owned();
            auth_args = json!([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                helper_path
            ]);
        } else {
            write_helper(
                &helper_path,
                "#!/bin/sh\nset +x\nexec /bin/cat \"$HOME/.yarpneuro-desktop/chatgpt-gateway-key\"\n",
            )?;
            auth_command = "/bin/cat".to_string();
            auth_args = json!([key_path]);
        }
        let catalog_json_path = catalog_path.to_string_lossy().into_owned();
        let edits = json!({"edits":[
            {"keyPath":"model","mergeStrategy":"replace","value":model},
            {"keyPath":"model_provider","mergeStrategy":"replace","value":"yarpneuro"},
            {"keyPath":"model_catalog_json","mergeStrategy":"replace","value":catalog_json_path},
            {"keyPath":"model_providers.yarpneuro","mergeStrategy":"replace","value":{
                "name":"YarpNeuro",
                "base_url":GATEWAY_BASE_URL,
                "wire_api":"responses",
                "auth":{"command":auth_command,"args":auth_args}
            }}
        ]});
        let written = server.request("config/batchWrite", edits)?;
        if written.get("status").and_then(Value::as_str) != Some("ok") {
            return Err(
                "Codex отказался сохранить настройки провайдера; проверьте политику организации"
                    .into(),
            );
        }
        verify_provider(
            &server.request("config/read", json!({}))?,
            &model,
            &catalog_path,
            &auth_command,
            &auth_args,
        )?;

        let available = ensure_image_skill(codex_home)?;
        let skill_path = available.join("SKILL.md");
        let builtin_path = codex_home
            .join("skills")
            .join(".system")
            .join("imagegen")
            .join("SKILL.md");
        let enabled = server.request(
            "skills/config/write",
            json!({"path":skill_path,"enabled":true}),
        )?;
        if enabled.get("effectiveEnabled").and_then(Value::as_bool) != Some(true) {
            return Err("не удалось включить навык генерации YarpNeuro".into());
        }
        let disabled = server.request(
            "skills/config/write",
            json!({"path":builtin_path,"enabled":false}),
        )?;
        if disabled.get("effectiveEnabled").and_then(Value::as_bool) != Some(false) {
            return Err("не удалось отключить встроенный навык генерации изображений".into());
        }
        let route = server.request(
        "config/batchWrite",
        json!({"edits":[{"keyPath":"features.image_generation","mergeStrategy":"replace","value":false}]}),
    )?;
        if route.get("status").and_then(Value::as_str) != Some("ok") {
            return Err("не удалось отключить встроенную генерацию изображений".into());
        }
        drop(server);

        let mut verify = Server::start(engine, codex_home, check_work)?;
        verify.initialize()?;
        verify_provider(
            &verify.request("config/read", json!({}))?,
            &model,
            &catalog_path,
            &auth_command,
            &auth_args,
        )?;
        let model_list = verify.request("model/list", json!({"limit":100}))?;
        verify_models(&model_list, &available_models)?;
        let image_config = verify.request("config/read", json!({}))?;
        if image_config
            .pointer("/config/features/image_generation")
            .and_then(Value::as_bool)
            != Some(false)
        {
            return Err("встроенная генерация изображений всё ещё включена".into());
        }
        let skills = verify.request(
            "skills/list",
            json!({"cwds":[check_work],"forceReload":true}),
        )?;
        verify_skills(&skills)?;
        Ok("провайдер и навык генерации YarpNeuro проверены".into())
    })
}

pub(super) fn check_environment() -> Result<(), String> {
    for name in [
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "CODEX_ACCESS_TOKEN",
        "OPENAI_BASE_URL",
    ] {
        if env::var(name).is_ok_and(|value| !value.is_empty()) {
            return Err(format!(
                "уберите из среды переменную {name}, она перекрывает настройки Codex"
            ));
        }
    }
    Ok(())
}

pub(super) fn codex_home() -> Result<PathBuf, String> {
    let home = home_dir()?;
    let path = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    if !path.is_absolute() || path == home || path.parent().is_none() {
        return Err("небезопасный каталог настроек Codex".into());
    }
    Ok(path)
}

fn find_cli_engine() -> Result<Option<Engine>, String> {
    if let Some(path) = env::var_os("YARPNEURO_CODEX_CLI_EXECUTABLE") {
        let path = PathBuf::from(path);
        return existing_engine(path)
            .map(Some)
            .ok_or_else(|| "указанный Codex CLI не найден".into());
    }
    find_path_engine()
}

fn find_desktop_engine() -> Result<Option<Engine>, String> {
    if !super::preflight::chatgpt_desktop_is_installed() {
        return Ok(None);
    }
    if let Some(path) = env::var_os("YARPNEURO_CODEX_EXECUTABLE") {
        let engine = existing_engine(PathBuf::from(path))
            .ok_or_else(|| "указанный компонент Codex не найден".to_string())?;
        return Ok(Some(engine));
    }
    let home = home_dir()?;
    #[cfg(target_os = "macos")]
    let candidates = vec![
        PathBuf::from("/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex"),
        PathBuf::from("/Applications/ChatGPT.app/Contents/Resources/codex"),
        PathBuf::from("/Applications/Codex.app/Contents/Resources/codex"),
        home.join("Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex"),
        home.join("Applications/ChatGPT.app/Contents/Resources/codex"),
    ];
    #[cfg(target_os = "linux")]
    let candidates = vec![
        PathBuf::from("/opt/chatgpt/resources/codex"),
        PathBuf::from("/usr/lib/chatgpt/resources/codex"),
        PathBuf::from("/usr/share/chatgpt/resources/codex"),
    ];
    #[cfg(target_os = "windows")]
    let candidates = windows_bundled_candidates()?;
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    let candidates: Vec<PathBuf> = Vec::new();
    for path in candidates {
        if let Some(engine) = existing_engine(path) {
            return Ok(Some(engine));
        }
    }
    let _ = home;
    Ok(None)
}

#[cfg(target_os = "windows")]
fn windows_bundled_candidates() -> Result<Vec<PathBuf>, String> {
    let Some(local) = env::var_os("LOCALAPPDATA") else {
        return Ok(Vec::new());
    };
    let root = PathBuf::from(local)
        .join("OpenAI")
        .join("Codex")
        .join("bin");
    let mut candidates = Vec::new();
    if let Ok(entries) = fs::read_dir(&root) {
        let mut versions: Vec<_> = entries
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .collect();
        versions.sort_by_key(|entry| {
            std::cmp::Reverse(entry.metadata().and_then(|m| m.modified()).ok())
        });
        for entry in versions {
            candidates.push(entry.path().join("codex.exe"));
        }
    }
    candidates.push(root.join("codex.exe"));
    Ok(candidates)
}

fn find_path_engine() -> Result<Option<Engine>, String> {
    let mut directories: Vec<PathBuf> = env::var_os("PATH")
        .map(|value| env::split_paths(&value).collect())
        .unwrap_or_default();
    directories.push(home_dir()?.join(".local").join("bin"));
    for directory in directories {
        let names: &[&str] = if cfg!(target_os = "windows") {
            &["codex.exe", "codex.cmd", "codex.bat"]
        } else {
            &["codex"]
        };
        for name in names {
            if let Some(engine) = existing_engine(directory.join(name)) {
                return Ok(Some(engine));
            }
        }
    }
    Ok(None)
}

pub(super) fn check_engine(executable: Option<&str>) -> Result<(), String> {
    resolve_engine(executable).map(|_| ())
}

pub(super) fn check_cli_engine(executable: Option<&str>) -> Result<(), String> {
    resolve_cli_engine(executable).map(|_| ())
}

pub(super) fn resolve_cli_engine_path(executable: Option<&str>) -> Result<PathBuf, String> {
    resolve_cli_engine(executable).map(|engine| engine.path)
}

fn resolve_cli_engine(executable: Option<&str>) -> Result<Engine, String> {
    let engine = if let Some(path) = executable {
        existing_engine(PathBuf::from(path))
            .ok_or_else(|| "указанный Codex CLI не найден или не запускается".to_string())?
    } else {
        find_cli_engine()?.ok_or_else(|| {
            "Codex CLI не найден в PATH; установите Codex CLI или задайте YARPNEURO_CODEX_CLI_EXECUTABLE"
                .to_string()
        })?
    };
    assert_version(&engine)?;
    Ok(engine)
}

pub(super) fn check_protocol(executable: Option<&str>) -> Result<(), String> {
    let engine = resolve_engine(executable)?;
    check_protocol_engine(&engine)
}

pub(super) fn check_cli_protocol(executable: Option<&str>) -> Result<(), String> {
    let engine = resolve_cli_engine(executable)?;
    check_protocol_engine(&engine)
}

fn check_protocol_engine(engine: &Engine) -> Result<(), String> {
    let temp = env::temp_dir().join(format!("yarpneuro-check-{}", Uuid::new_v4().simple()));
    let home = temp.join("home");
    let work = temp.join("work");
    let result = (|| {
        ensure_directory(&home, true)?;
        ensure_directory(&work, true)?;
        let mut server = Server::start(engine, &home, &work)?;
        server.initialize()?;
        let config = server.request("config/read", json!({}))?;
        if !config.get("config").is_some_and(Value::is_object) {
            return Err("Codex вернул настройки в неподдерживаемом формате".into());
        }
        let catalog = read_bundled_catalog(engine, &home, &work)?;
        serde_json::from_slice::<Value>(&catalog)
            .map_err(|_| "встроенный каталог моделей Codex повреждён".to_string())?;
        Ok(())
    })();
    if temp.exists() && fs::remove_dir_all(&temp).is_err() && result.is_ok() {
        return Err("не удалось удалить временный каталог проверки Codex".into());
    }
    result
}

fn resolve_engine(executable: Option<&str>) -> Result<Engine, String> {
    if let Some(path) = executable {
        let engine = existing_engine(PathBuf::from(path))
            .ok_or_else(|| "указанный Codex не найден или не запускается".to_string())?;
        assert_version(&engine)?;
        return Ok(engine);
    }
    let candidates = [find_desktop_engine(), find_cli_engine()];
    let mut error = CHATGPT_CODEX_ENGINE_NOT_FOUND.to_string();
    for candidate in candidates {
        match candidate {
            Ok(Some(engine)) => match assert_version(&engine) {
                Ok(()) => return Ok(engine),
                Err(reason) => error = reason,
            },
            Ok(None) => (),
            Err(reason) if error == CHATGPT_CODEX_ENGINE_NOT_FOUND => error = reason,
            Err(_) => (),
        }
    }
    Err(error)
}

fn existing_engine(path: PathBuf) -> Option<Engine> {
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(&path).ok()?.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    Some(Engine { path })
}

fn assert_version(engine: &Engine) -> Result<(), String> {
    let output = run_engine(engine, &["--version"], None, None)?;
    if !output.status.success() {
        return Err("не удалось проверить версию Codex".into());
    }
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    let mut words = text.split_whitespace();
    let version = loop {
        let Some(word) = words.next() else { break None };
        if word == "codex-cli" {
            break words.next().and_then(parse_version);
        }
    };
    if version.is_some_and(|version| version >= (0, 167, 0)) {
        Ok(())
    } else {
        Err("для настройки требуется Codex версии 0.167.0 или новее".into())
    }
}

fn parse_version(value: &str) -> Option<(u64, u64, u64)> {
    let mut parts = value.trim_start_matches('v').split('.');
    Some((
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts
            .next()
            .unwrap_or("0")
            .split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()?,
    ))
}

fn run_engine(
    engine: &Engine,
    args: &[&str],
    config_home: Option<&Path>,
    workdir: Option<&Path>,
) -> Result<std::process::Output, String> {
    let mut command = engine_command(engine, args)?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_API_KEY")
        .env_remove("CODEX_ACCESS_TOKEN")
        .env_remove("YARPNEURO_API_KEY")
        .env_remove("BIFROST_API_KEY");
    if let Some(home) = config_home {
        command.env("CODEX_HOME", home);
    }
    if let Some(workdir) = workdir {
        command.current_dir(workdir);
    }
    command
        .output()
        .map_err(|_| "не удалось запустить Codex".into())
}

fn engine_command(engine: &Engine, args: &[&str]) -> Result<Command, String> {
    #[cfg(windows)]
    {
        let extension = engine
            .path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default();
        if extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat") {
            let path = engine.path.to_string_lossy();
            if path.chars().any(|character| {
                matches!(
                    character,
                    '%' | '!' | '^' | '&' | '|' | '<' | '>' | '"' | '\r' | '\n'
                )
            }) {
                return Err("путь к Codex CLI содержит неподдерживаемые символы".into());
            }
            let comspec = env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
            let command_line = format!("\"\"{path}\" {}\"", args.join(" "));
            let mut command = Command::new(comspec);
            command.args(["/d", "/s", "/c", &command_line]);
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
            return Ok(command);
        }
    }
    let mut command = Command::new(&engine.path);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    Ok(command)
}

fn read_bundled_catalog(
    engine: &Engine,
    check_home: &Path,
    work: &Path,
) -> Result<Vec<u8>, String> {
    let output = run_engine(
        engine,
        &["debug", "models", "--bundled"],
        Some(check_home),
        Some(work),
    )?;
    if !output.status.success() {
        return Err("не удалось прочитать встроенный каталог моделей Codex".into());
    }
    Ok(output.stdout)
}

fn configure_catalog(
    mut catalog: Value,
    bundled_catalog: &Value,
    requested: &[String],
) -> Result<(Value, Vec<String>), String> {
    let bundled_models = bundled_catalog
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| "встроенный каталог Codex не содержит список моделей".to_string())?;
    let models = catalog
        .get_mut("models")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| "каталог Codex не содержит список моделей".to_string())?;
    let mut slugs = std::collections::HashSet::new();
    for item in models.iter_mut() {
        let slug = item
            .get("slug")
            .and_then(Value::as_str)
            .ok_or_else(|| "модель в каталоге Codex не содержит slug".to_string())?;
        if !slugs.insert(slug.to_string()) {
            return Err("каталог Codex содержит повторяющиеся модели".into());
        }
        if let Some(label) = item.get("display_name").and_then(Value::as_str) {
            if let Some(rest) = label.strip_prefix("Bifrost: ") {
                item["display_name"] = json!(format!("YarpNeuro: {rest}"));
            }
        }
    }
    let mut aliases = Vec::new();
    let mut available = Vec::new();
    for candidate in requested {
        let (model_type, version) = parse_model_slug(candidate)
            .ok_or_else(|| format!("модель {candidate} имеет неизвестный тип или версию"))?;
        let base = candidate.strip_prefix("openai/").unwrap_or(&candidate);
        let template = models
            .iter()
            .find(|entry| {
                entry.get("slug").and_then(Value::as_str) == Some(candidate.as_str())
                    || entry.get("slug").and_then(Value::as_str) == Some(base)
            })
            .or_else(|| find_model_template(models, model_type))
            .or_else(|| find_model_template(bundled_models, model_type))
            .ok_or_else(|| {
                format!(
                    "в каталоге Codex нет шаблона для модели типа {}",
                    model_type.name()
                )
            })?;
        let mut alias = template.clone();
        alias["slug"] = json!(candidate);
        alias["display_name"] = json!(format!(
            "YarpNeuro: GPT-{} {}",
            version
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join("."),
            model_type.name()
        ));
        alias["priority"] = json!(0);
        if alias.get("upgrade").is_some() {
            alias["upgrade"] = Value::Null;
        }
        aliases.push(alias);
        available.push(candidate.clone());
    }
    aliases.reverse();
    models.retain(|entry| {
        let Some(slug) = entry.get("slug").and_then(Value::as_str) else {
            return true;
        };
        let exact_alias = aliases
            .iter()
            .any(|alias| alias.get("slug").and_then(Value::as_str) == Some(slug));
        let gateway_alias = entry
            .get("display_name")
            .and_then(Value::as_str)
            .is_some_and(|name| name.starts_with("YarpNeuro: ") || name.starts_with("Bifrost: "))
            && parse_model_slug(slug).is_some_and(|(kind, _)| {
                requested.iter().any(|requested| {
                    parse_model_slug(requested).is_some_and(|(wanted, _)| wanted == kind)
                })
            });
        !exact_alias && !gateway_alias
    });
    models.splice(0..0, aliases);
    Ok((catalog, available))
}

fn find_model_template(models: &[Value], model_type: ModelType) -> Option<&Value> {
    models
        .iter()
        .filter_map(|entry| {
            let slug = entry.get("slug")?.as_str()?;
            let (kind, version) = parse_model_slug(slug)?;
            (kind == model_type).then_some((entry, version))
        })
        .max_by(|(_, left), (_, right)| compare_versions(left, right))
        .map(|(entry, _)| entry)
}

fn ensure_image_skill(codex_home: &Path) -> Result<PathBuf, String> {
    let skill = codex_home.join("skills").join("yarpneuro-imagegen");
    ensure_directory(&skill, false)?;
    let scripts = skill.join("scripts");
    ensure_directory(&scripts, false)?;
    write_private(
        &skill.join("SKILL.md"),
        include_bytes!("../../resources/yarpneuro-imagegen/SKILL.md"),
    )?;
    write_private(
        &scripts.join("generate.sh"),
        include_bytes!("../../resources/yarpneuro-imagegen/scripts/generate.sh"),
    )?;
    write_private(
        &scripts.join("generate.ps1"),
        include_bytes!("../../resources/yarpneuro-imagegen/scripts/generate.ps1"),
    )?;
    write_private(
        &scripts.join("response.awk"),
        include_bytes!("../../resources/yarpneuro-imagegen/scripts/response.awk"),
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            scripts.join("generate.sh"),
            fs::Permissions::from_mode(0o700),
        )
        .map_err(|_| "не удалось разрешить запуск навыка YarpNeuro".to_string())?;
    }
    Ok(skill)
}

fn image_skill_file_paths(codex_home: &Path) -> [PathBuf; 4] {
    let skill = codex_home.join("skills").join("yarpneuro-imagegen");
    [
        skill.join("SKILL.md"),
        skill.join("scripts").join("generate.sh"),
        skill.join("scripts").join("generate.ps1"),
        skill.join("scripts").join("response.awk"),
    ]
}

fn is_yarpneuro_config(config: &serde_json::Map<String, Value>) -> bool {
    let Some(provider_name) = config.get("model_provider").and_then(Value::as_str) else {
        return false;
    };
    config
        .get("model_providers")
        .and_then(Value::as_object)
        .and_then(|providers| providers.get(provider_name))
        .and_then(|provider| provider.get("base_url"))
        .and_then(Value::as_str)
        .is_some_and(|url| url.trim_end_matches('/') == GATEWAY_BASE_URL)
}

fn verify_provider(
    result: &Value,
    model: &str,
    catalog_path: &Path,
    command: &str,
    args: &Value,
) -> Result<(), String> {
    let config = result
        .get("config")
        .ok_or_else(|| "не удалось прочитать действующие настройки Codex".to_string())?;
    let provider = config
        .pointer("/model_providers/yarpneuro")
        .ok_or_else(|| "настройки провайдера YarpNeuro не найдены".to_string())?;
    let actual_args = provider.pointer("/auth/args").unwrap_or(&Value::Null);
    if config.get("model").and_then(Value::as_str) != Some(model)
        || config.get("model_provider").and_then(Value::as_str) != Some("yarpneuro")
        || config.get("model_catalog_json").and_then(Value::as_str)
            != Some(catalog_path.to_string_lossy().as_ref())
        || provider.get("base_url").and_then(Value::as_str) != Some(GATEWAY_BASE_URL)
        || provider.get("wire_api").and_then(Value::as_str) != Some("responses")
        || provider.pointer("/auth/command").and_then(Value::as_str) != Some(command)
        || actual_args != args
    {
        return Err("действующие настройки Codex не совпадают с YarpNeuro".into());
    }
    Ok(())
}

fn verify_models(result: &Value, requested: &[String]) -> Result<(), String> {
    let models = result
        .pointer("/data")
        .and_then(Value::as_array)
        .ok_or_else(|| "Codex не вернул список доступных моделей".to_string())?;
    for required in requested {
        if !models
            .iter()
            .any(|item| item.get("model").and_then(Value::as_str) == Some(required))
        {
            return Err(format!("модель {required} не появилась в списке Codex"));
        }
    }
    Ok(())
}

fn verify_skills(result: &Value) -> Result<(), String> {
    let groups = result
        .pointer("/data")
        .and_then(Value::as_array)
        .ok_or_else(|| "Codex не вернул список навыков".to_string())?;
    let mut enabled_gateway = false;
    let mut enabled_builtin = false;
    for group in groups {
        if let Some(skills) = group.get("skills").and_then(Value::as_array) {
            for skill in skills {
                let name = skill
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let enabled = skill
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let scope = skill
                    .get("scope")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                enabled_gateway |= name == "yarpneuro-imagegen" && enabled;
                enabled_builtin |= name == "imagegen" && scope == "system" && enabled;
            }
        }
    }
    if !enabled_gateway || enabled_builtin {
        return Err("активные правила Codex не выбрали навык генерации YarpNeuro".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yarpneuro_detection_checks_the_active_provider_endpoint() {
        let configured = json!({
            "model_provider": "yarpneuro",
            "model_providers": {
                "yarpneuro": {"base_url": "https://neuro.tfcp.ru/v1"}
            }
        });
        let custom_provider_with_same_name = json!({
            "model_provider": "yarpneuro",
            "model_providers": {
                "yarpneuro": {"base_url": "https://custom.example/v1"}
            }
        });

        assert!(is_yarpneuro_config(configured.as_object().unwrap()));
        assert!(!is_yarpneuro_config(
            custom_provider_with_same_name.as_object().unwrap()
        ));
    }

    #[test]
    fn latest_models_selects_the_highest_version_for_each_type() {
        let model_ids = [
            "anthropic/claude-opus-5-5".to_string(),
            "openai/gpt-6.1-terra".to_string(),
            "openai/gpt-6.10-terra".to_string(),
            "openai/gpt-6.2-sol".to_string(),
            "openai/gpt-6.3-sol".to_string(),
            "openai/gpt-6.2-luna".to_string(),
            "openai/gpt-6.4-astra".to_string(),
            "other/gpt-99.0-terra".to_string(),
        ];

        assert_eq!(
            latest_openai_models(&model_ids).unwrap(),
            [
                "openai/gpt-6.2-luna",
                "openai/gpt-6.10-terra",
                "openai/gpt-6.3-sol",
                "openai/gpt-6.4-astra",
            ]
        );
    }

    #[test]
    fn latest_models_requires_all_four_model_types() {
        let model_ids = [
            "openai/gpt-6.2-terra".to_string(),
            "openai/gpt-6.2-sol".to_string(),
        ];

        assert!(latest_openai_models(&model_ids).is_err());
    }

    #[test]
    fn catalog_uses_same_type_templates_for_new_ids_and_removes_old_gateway_versions() {
        let previous = json!({"models":[
            {"slug":"gpt-6.1-luna","display_name":"YarpNeuro: GPT-6.1 Luna"},
            {"slug":"gpt-6.1-terra","display_name":"YarpNeuro: GPT-6.1 Terra"},
            {"slug":"custom/model","display_name":"Custom model"}
        ]});
        let bundled = json!({"models":[
            {"slug":"gpt-6.1-luna","display_name":"GPT-6.1 Luna"},
            {"slug":"gpt-6.1-terra","display_name":"GPT-6.1 Terra"},
            {"slug":"gpt-6-sol","display_name":"GPT-6 Sol"},
            {"slug":"gpt-6-astra","display_name":"GPT-6 Astra"}
        ]});
        let requested = [
            "openai/gpt-6.2-luna",
            "openai/gpt-6.10-terra",
            "openai/gpt-6.3-sol",
            "openai/gpt-6.4-astra",
        ]
        .map(str::to_string);

        let (catalog, installed) = configure_catalog(previous, &bundled, &requested).unwrap();
        let models = catalog["models"].as_array().unwrap();
        let slugs: Vec<_> = models
            .iter()
            .filter_map(|model| model.get("slug").and_then(Value::as_str))
            .collect();

        assert_eq!(installed, requested);
        assert!(slugs.contains(&"openai/gpt-6.10-terra"));
        assert!(slugs.contains(&"openai/gpt-6.3-sol"));
        assert!(slugs.contains(&"openai/gpt-6.4-astra"));
        assert!(!slugs.contains(&"gpt-6.1-terra"));
        assert!(slugs.contains(&"custom/model"));
    }

    #[test]
    fn model_list_default_flag_does_not_override_confirmed_config() {
        let requested = vec![
            "openai/gpt-6.2-luna".to_string(),
            "openai/gpt-6.10-terra".to_string(),
            "openai/gpt-6.3-sol".to_string(),
            "openai/gpt-6.4-astra".to_string(),
        ];
        let response = json!({"data": requested.iter().map(|model| json!({
            "model": model,
            "isDefault": false
        })).collect::<Vec<_>>()});

        assert!(verify_models(&response, &requested).is_ok());
    }
}

struct Server {
    child: Child,
    input: ChildStdin,
    responses: Receiver<Result<String, String>>,
    next_id: u64,
}

impl Server {
    fn start(engine: &Engine, config_home: &Path, work: &Path) -> Result<Self, String> {
        let mut command = engine_command(engine, &["app-server"])?;
        command
            .current_dir(work)
            .env("CODEX_HOME", config_home)
            .env_remove("OPENAI_API_KEY")
            .env_remove("CODEX_API_KEY")
            .env_remove("CODEX_ACCESS_TOKEN")
            .env_remove("YARPNEURO_API_KEY")
            .env_remove("BIFROST_API_KEY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|_| "не удалось запустить протокол настройки Codex".to_string())?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| "не удалось открыть канал Codex".to_string())?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| "не удалось прочитать ответ Codex".to_string())?;
        let (sender, responses) = mpsc::channel();
        thread::spawn(move || {
            let reader = BufReader::new(output);
            for line in reader.lines() {
                let response = line.map_err(|_| "Codex закрыл канал ответа".to_string());
                if sender.send(response).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            responses,
            next_id: 1,
        })
    }

    fn initialize(&mut self) -> Result<(), String> {
        self.request(
            "initialize",
            json!({
                "clientInfo":{"name":"yarpneuro-installer","version":env!("CARGO_PKG_VERSION")},
                "capabilities":{"experimentalApi":true}
            }),
        )?;
        writeln!(self.input, "{{\"method\":\"initialized\"}}")
            .map_err(|_| "Codex не принял уведомление initialized".to_string())?;
        self.input
            .flush()
            .map_err(|_| "не удалось отправить запрос Codex".to_string())?;
        Ok(())
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let request = json!({"id":id,"method":method,"params":params});
        serde_json::to_writer(&mut self.input, &request)
            .map_err(|_| "не удалось подготовить запрос Codex".to_string())?;
        self.input
            .write_all(b"\n")
            .and_then(|()| self.input.flush())
            .map_err(|_| "Codex не принял запрос настройки".to_string())?;

        loop {
            let line = self
                .responses
                .recv_timeout(Duration::from_secs(30))
                .map_err(|_| "Codex не ответил на запрос за 30 секунд".to_string())??;
            let Ok(response) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if response.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = response.get("error") {
                let message = error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("операция отклонена");
                return Err(format!("Codex отклонил запрос {method}: {message}"));
            }
            return response
                .get("result")
                .cloned()
                .ok_or_else(|| format!("Codex не вернул результат {method}"));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.input.flush();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
