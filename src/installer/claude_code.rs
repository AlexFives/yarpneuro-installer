use std::{env, fs, path::PathBuf};

use serde_json::{Map, Value, json};

use super::credentials::{Credentials, home_dir, read_json_object, refuse_symlink, write_private};

const OVERRIDES: &[&str] = &[
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_PROFILE",
    "ANTHROPIC_MODEL",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_MANTLE",
];

pub fn configure(credentials: &Credentials) -> Result<String, String> {
    check_environment()?;
    let config_dir = match env::var_os("CLAUDE_CONFIG_DIR") {
        Some(value) => {
            let path = PathBuf::from(value);
            if !path.is_absolute() {
                return Err("CLAUDE_CONFIG_DIR должен быть абсолютным путём".into());
            }
            path
        }
        None => home_dir()?.join(".claude"),
    };
    if !config_dir.is_absolute() || config_dir == home_dir()? || config_dir.parent().is_none() {
        return Err("небезопасный каталог настроек Claude Code".into());
    }
    refuse_symlink(&config_dir)?;
    fs::create_dir_all(&config_dir)
        .map_err(|_| "не удалось создать каталог Claude Code".to_string())?;
    refuse_symlink(&config_dir)?;
    let settings_path = config_dir.join("settings.json");
    let mut settings = read_json_object(&settings_path)?;

    let mut env_values = settings
        .remove("env")
        .unwrap_or_else(|| Value::Object(Map::new()))
        .as_object()
        .cloned()
        .ok_or_else(|| "поле env в Claude Code должно быть JSON-объектом".to_string())?;

    for key in OVERRIDES {
        env_values.remove(*key);
    }
    for key in [
        "ANTHROPIC_BASE_URL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    ] {
        env_values.remove(key);
    }
    if let Some(headers) = env_values.get("ANTHROPIC_CUSTOM_HEADERS") {
        let value = headers
            .as_str()
            .ok_or_else(|| "ANTHROPIC_CUSTOM_HEADERS должен быть строкой".to_string())?;
        let kept = value
            .lines()
            .filter(|line| !is_conflicting_header(line))
            .collect::<Vec<_>>()
            .join("\n");
        if kept.trim().is_empty() {
            env_values.remove("ANTHROPIC_CUSTOM_HEADERS");
        } else {
            env_values.insert("ANTHROPIC_CUSTOM_HEADERS".into(), Value::String(kept));
        }
    }
    env_values.insert(
        "ANTHROPIC_BASE_URL".into(),
        json!("https://neuro.tfcp.ru/anthropic"),
    );
    env_values.insert(
        "ANTHROPIC_DEFAULT_OPUS_MODEL".into(),
        json!("anthropic/claude-opus-5-5"),
    );
    env_values.insert(
        "ANTHROPIC_DEFAULT_SONNET_MODEL".into(),
        json!("anthropic/claude-sonnet-5-5"),
    );
    env_values.insert(
        "ANTHROPIC_DEFAULT_HAIKU_MODEL".into(),
        json!("anthropic/claude-haiku-5-5"),
    );

    settings.insert("env".into(), Value::Object(env_values));
    settings.insert("model".into(), json!("opus"));
    let helper = if cfg!(target_os = "windows") {
        "type \"%USERPROFILE%\\.yarpneuro-desktop\\claude-code-gateway-key\""
    } else {
        "cat \"$HOME/.yarpneuro-desktop/claude-code-gateway-key\""
    };
    settings.insert("apiKeyHelper".into(), json!(helper));

    write_private(
        &settings_path,
        format!("{}\n", Value::Object(settings)).as_bytes(),
    )?;
    let _ = credentials;
    Ok("настройки сохранены; проверьте подключение в новом сеансе".into())
}

fn check_environment() -> Result<(), String> {
    for name in OVERRIDES {
        if env::var(name).is_ok_and(|value| !value.is_empty()) {
            return Err(format!(
                "уберите из среды переменную {name}, она перекрывает настройки Claude Code"
            ));
        }
    }
    if let Ok(base) = env::var("ANTHROPIC_BASE_URL") {
        if !base.is_empty() && base != "https://neuro.tfcp.ru/anthropic" {
            return Err("уберите конфликтующую переменную ANTHROPIC_BASE_URL из среды".into());
        }
    }
    if let Ok(headers) = env::var("ANTHROPIC_CUSTOM_HEADERS") {
        if headers.lines().any(is_conflicting_header) {
            return Err("уберите конфликтующий ключ из ANTHROPIC_CUSTOM_HEADERS".into());
        }
    }
    Ok(())
}

fn is_conflicting_header(line: &str) -> bool {
    let Some((name, _)) = line.split_once(':') else {
        return false;
    };
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "authorization" | "x-api-key" | "x-bf-vk"
    )
}
