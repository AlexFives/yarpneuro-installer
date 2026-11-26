use std::{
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
    refuse_symlink, restore_files, write_helper, write_private,
};

const DEFAULT_MODEL: &str = "openai/gpt-6.1-terra";
const DEFAULT_MODELS: &[&str] = &[
    "openai/gpt-6.1-terra",
    "openai/gpt-6.1-sol",
    "openai/gpt-6-astra",
    "openai/gpt-6-sol",
    "openai/gpt-6-luna",
    "openai/gpt-5.6-sol",
    "openai/gpt-5.6-terra",
    "openai/gpt-5.6-luna",
];

#[derive(Clone)]
struct Engine {
    path: PathBuf,
}

pub fn configure(
    selection: super::TargetSelection,
    credentials: &Credentials,
    key: &str,
) -> Result<String, String> {
    check_environment()?;
    let codex_home = codex_home()?;
    ensure_directory(&codex_home, true)?;
    for name in ["config.toml", "auth.json"] {
        refuse_symlink(&codex_home.join(name))?;
    }

    let cli = if selection.codex_cli {
        let engine = find_cli_engine()?;
        assert_version(&engine)?;
        Some(engine)
    } else {
        None
    };
    let engine = if selection.chatgpt_desktop {
        if let Some(cli) = cli.clone() {
            cli
        } else {
            find_desktop_engine()?.or(find_path_engine()?)
                .ok_or_else(|| "не найден компонент Codex. Откройте ChatGPT Desktop один раз или задайте YARPNEURO_CODEX_EXECUTABLE".to_string())?
        }
    } else {
        cli.ok_or_else(|| "не найден Codex CLI".to_string())?
    };
    assert_version(&engine)?;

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

    let explicit_model = env::var("YARPNEURO_MODEL")
        .ok()
        .filter(|value| !value.is_empty());
    let previous_model = config.get("model").and_then(Value::as_str).filter(|_| {
        matches!(
            config.get("model_provider").and_then(Value::as_str),
            Some("yarpneuro" | "bifrost")
        )
    });
    let model = explicit_model
        .as_deref()
        .or(previous_model)
        .unwrap_or(DEFAULT_MODEL)
        .to_string();
    if !valid_model_id(&model) {
        return Err("имя модели содержит неподдерживаемые символы".into());
    }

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
        _ => read_bundled_catalog(engine, check_home, check_work)?,
    };
    let catalog: Value = serde_json::from_slice(&source_catalog)
        .map_err(|_| "каталог моделей Codex содержит некорректный JSON".to_string())?;
    let explicit_models = env::var("YARPNEURO_MODELS")
        .ok()
        .is_some_and(|value| !value.trim().is_empty());
    let requested = requested_models(&model, explicit_models)?;
    let (catalog, available_models) = configure_catalog(catalog, &requested, explicit_models)?;
    let catalog_path = codex_home.join(format!(
        "yarpneuro-desktop-models-{}.json",
        Uuid::new_v4().simple()
    ));
    let (key_path, helper_path) = key_helper_paths(&credentials.root, KeyKind::Codex)?;
    if !is_yarpneuro_config(config) {
        let mut paths = vec![
            codex_home.join("config.toml"),
            catalog_path.clone(),
            key_path.clone(),
            helper_path.clone(),
        ];
        paths.extend(image_skill_file_paths(codex_home));
        backup_files(credentials, "codex", &paths)?;
    }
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
            "base_url":"https://neuro.tfcp.ru/v1",
            "wire_api":"responses",
            "auth":{"command":auth_command,"args":auth_args}
        }}
    ]});
    let written = server.request("config/batchWrite", edits)?;
    if written.get("status").and_then(Value::as_str) != Some("ok") {
        return Err(
            "Codex отказался сохранить настройки провайдера; проверьте политику организации".into(),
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
}

fn check_environment() -> Result<(), String> {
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

fn codex_home() -> Result<PathBuf, String> {
    let home = home_dir()?;
    let path = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    if !path.is_absolute() || path == home || path.parent().is_none() {
        return Err("небезопасный каталог настроек Codex".into());
    }
    Ok(path)
}

fn find_cli_engine() -> Result<Engine, String> {
    if let Some(path) = env::var_os("YARPNEURO_CODEX_CLI_EXECUTABLE") {
        let path = PathBuf::from(path);
        return existing_engine(path).ok_or_else(|| "указанный Codex CLI не найден".into());
    }
    find_path_engine()?.ok_or_else(|| "Codex CLI не найден в PATH; установите Codex CLI или задайте YARPNEURO_CODEX_CLI_EXECUTABLE".into())
}

fn find_desktop_engine() -> Result<Option<Engine>, String> {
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
    let Some(path_value) = env::var_os("PATH") else {
        return Ok(None);
    };
    for directory in env::split_paths(&path_value) {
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
    requested: &[String],
    explicit: bool,
) -> Result<(Value, Vec<String>), String> {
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
        let base = candidate.strip_prefix("openai/").unwrap_or(&candidate);
        let Some(template) = models.iter().find(|entry| {
            entry.get("slug").and_then(Value::as_str) == Some(candidate.as_str())
                || entry.get("slug").and_then(Value::as_str) == Some(base)
        }) else {
            if explicit || candidate == &requested[0] {
                return Err(format!("модель {candidate} отсутствует в каталоге Codex"));
            }
            continue;
        };
        let mut alias = template.clone();
        alias["slug"] = json!(candidate);
        let name = alias
            .get("display_name")
            .and_then(Value::as_str)
            .unwrap_or(&candidate)
            .to_string();
        if !name.starts_with("YarpNeuro: ") {
            alias["display_name"] = json!(format!("YarpNeuro: {name}"));
        }
        alias["priority"] = json!(0);
        if alias.get("upgrade").is_some() {
            alias["upgrade"] = Value::Null;
        }
        aliases.push(alias);
        available.push(candidate.clone());
    }
    aliases.reverse();
    models.retain(|entry| {
        entry
            .get("slug")
            .and_then(Value::as_str)
            .is_none_or(|slug| {
                !aliases
                    .iter()
                    .any(|alias| alias.get("slug").and_then(Value::as_str) == Some(slug))
            })
    });
    models.splice(0..0, aliases);
    Ok((catalog, available))
}

fn requested_models(model: &str, explicit: bool) -> Result<Vec<String>, String> {
    let requested: Vec<String> = if explicit {
        env::var("YARPNEURO_MODELS")
            .map_err(|_| "не удалось прочитать список моделей".to_string())?
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .collect()
    } else {
        DEFAULT_MODELS
            .iter()
            .map(|value| (*value).to_string())
            .collect()
    };
    let mut result = vec![model.to_string()];
    for candidate in requested {
        if !valid_model_id(&candidate) {
            return Err("имя модели содержит недопустимые символы".into());
        }
        if !result.contains(&candidate) {
            result.push(candidate);
        }
        if result.len() > 64 {
            return Err("укажите не более 64 моделей".into());
        }
    }
    Ok(result)
}

fn valid_model_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'/' | b'-'))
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
        .is_some_and(|url| url.trim_end_matches('/') == "https://neuro.tfcp.ru/v1")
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
        || provider.get("base_url").and_then(Value::as_str) != Some("https://neuro.tfcp.ru/v1")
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
    if !models.iter().any(|item| {
        item.get("model").and_then(Value::as_str) == Some(requested[0].as_str())
            && item.get("isDefault").and_then(Value::as_bool) == Some(true)
    }) {
        return Err("модель YarpNeuro не выбрана моделью по умолчанию".into());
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
