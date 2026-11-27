use std::{env, fs, path::PathBuf};

use serde_json::{Map, Value, json};

use super::credentials::{
    Credentials, KeyKind, backup_files, home_dir, read_json_object, refuse_symlink, restore_files,
    with_rollback, write_private,
};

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

const YARPNEURO_BASE_URL: &str = "https://neuro.tfcp.ru/anthropic";

pub fn configure(credentials: &Credentials, key: &str) -> Result<String, String> {
    check_environment()?;
    let config_dir = config_dir()?;
    refuse_symlink(&config_dir)?;
    fs::create_dir_all(&config_dir)
        .map_err(|_| "не удалось создать каталог Claude Code".to_string())?;
    refuse_symlink(&config_dir)?;
    let settings_path = config_dir.join("settings.json");
    let mut settings = read_json_object(&settings_path)?;
    let key_path = credentials.key_path(KeyKind::ClaudeCode);
    if !is_yarpneuro(&settings) {
        backup_files(
            credentials,
            "claude-code",
            &[settings_path.clone(), key_path],
        )?;
    }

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
    env_values.insert("ANTHROPIC_BASE_URL".into(), json!(YARPNEURO_BASE_URL));
    env_values.insert(
        "ANTHROPIC_DEFAULT_OPUS_MODEL".into(),
        json!(super::CLAUDE_MODELS[0]),
    );
    env_values.insert(
        "ANTHROPIC_DEFAULT_SONNET_MODEL".into(),
        json!(super::CLAUDE_MODELS[1]),
    );
    env_values.insert(
        "ANTHROPIC_DEFAULT_HAIKU_MODEL".into(),
        json!(super::CLAUDE_MODELS[2]),
    );

    settings.insert("env".into(), Value::Object(env_values));
    settings.insert("model".into(), json!("opus"));
    let helper = if cfg!(target_os = "windows") {
        "type \"%USERPROFILE%\\.yarpneuro-desktop\\claude-code-gateway-key\""
    } else {
        "cat \"$HOME/.yarpneuro-desktop/claude-code-gateway-key\""
    };
    settings.insert("apiKeyHelper".into(), json!(helper));

    let encoded_settings = format!("{}\n", Value::Object(settings));
    let key_path = credentials.key_path(KeyKind::ClaudeCode);
    let paths = [settings_path.clone(), key_path];
    let roots = [config_dir, credentials.root.clone()];
    with_rollback(credentials, &paths, &roots, || {
        credentials.store(KeyKind::ClaudeCode, key)?;
        write_private(&settings_path, encoded_settings.as_bytes())?;
        Ok("настройки сохранены; проверьте подключение в новом сеансе".into())
    })
}

pub fn restore(credentials: &Credentials) -> Result<String, String> {
    let config_dir = config_dir()?;
    let allowed_roots = [config_dir, credentials.root.clone()];
    restore_files(
        credentials,
        "claude-code",
        "Claude Code CLI",
        &allowed_roots,
    )?;
    Ok("предыдущая конфигурация Claude Code CLI восстановлена".into())
}

pub(super) fn config_dir() -> Result<PathBuf, String> {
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
    Ok(config_dir)
}

fn is_yarpneuro(settings: &Map<String, Value>) -> bool {
    let base_url = settings
        .get("env")
        .and_then(Value::as_object)
        .and_then(|env| env.get("ANTHROPIC_BASE_URL"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim_end_matches('/');
    base_url == YARPNEURO_BASE_URL
}

pub(super) fn check_environment() -> Result<(), String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yarpneuro_detection_checks_the_active_base_url() {
        let configured = serde_json::from_value::<Map<String, Value>>(json!({
            "env": {"ANTHROPIC_BASE_URL": "https://neuro.tfcp.ru/anthropic/"}
        }))
        .unwrap();
        let other_provider = serde_json::from_value::<Map<String, Value>>(json!({
            "env": {"ANTHROPIC_BASE_URL": "https://api.anthropic.com"},
            "apiKeyHelper": "cat $HOME/.yarpneuro-desktop/claude-code-gateway-key"
        }))
        .unwrap();

        assert!(is_yarpneuro(&configured));
        assert!(!is_yarpneuro(&other_provider));
    }
}
