use super::super::claude_desktop;
use std::{env, fs, path::PathBuf};

pub(super) fn check_desktop_policy() -> Result<(), String> {
    if env::var_os("CLAUDE_USER_DATA_DIR").is_some_and(|value| !value.is_empty()) {
        return Err("Claude Desktop использует нестандартный каталог данных.".into());
    }
    claude_desktop::check_policy()
}

pub(super) fn conflicts_with_managed_settings(settings: &serde_json::Value) -> bool {
    const KEYS: &[&str] = &[
        "model",
        "apiKeyHelper",
        "availableModels",
        "deniedModels",
        "forceLoginMethod",
        "forceLoginGatewayUrl",
        "enforceAnthropicSignIn",
    ];
    const ENV: &[&str] = &[
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_PROFILE",
        "ANTHROPIC_BASE_URL",
        "ANTHROPIC_MODEL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        "ANTHROPIC_CUSTOM_HEADERS",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
        "CLAUDE_CODE_USE_ANTHROPIC_AWS",
        "CLAUDE_CODE_USE_MANTLE",
    ];
    KEYS.iter().any(|name| settings.get(name).is_some())
        || settings
            .get("env")
            .and_then(serde_json::Value::as_object)
            .is_some_and(|env| ENV.iter().any(|name| env.contains_key(*name)))
}

pub(super) fn check_claude_code_policy() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let root = PathBuf::from("/Library/Application Support/ClaudeCode");
    #[cfg(target_os = "linux")]
    let root = PathBuf::from("/etc/claude-code");
    #[cfg(windows)]
    let root =
        PathBuf::from(env::var_os("ProgramFiles").unwrap_or_else(|| "C:\\Program Files".into()))
            .join("ClaudeCode");
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    let root = PathBuf::new();
    let mut paths = vec![root.join("managed-settings.json")];
    let directory = root.join("managed-settings.d");
    if directory.exists() {
        let entries = fs::read_dir(&directory)
            .map_err(|_| format!("Не удалось прочитать {}", directory.display()))?;
        for entry in entries {
            let path = entry
                .map_err(|_| format!("Не удалось прочитать {}", directory.display()))?
                .path();
            if path.extension().and_then(|value| value.to_str()) == Some("json") {
                paths.push(path);
            }
        }
    }
    for path in paths {
        if !path.exists() {
            continue;
        }
        let data = fs::read(&path).map_err(|_| {
            format!(
                "Не удалось прочитать управляемые настройки {}",
                path.display()
            )
        })?;
        if data.len() > 16 * 1024 * 1024 {
            return Err(format!(
                "Файл управляемых настроек {} слишком велик.",
                path.display()
            ));
        }
        let settings: serde_json::Value = serde_json::from_slice(&data).map_err(|_| {
            format!(
                "Управляемые настройки {} содержат некорректный JSON.",
                path.display()
            )
        })?;
        if conflicts_with_managed_settings(&settings) {
            return Err(format!(
                "Управляемые настройки {} могут перекрыть конфигурацию YarpNeuro.",
                path.display()
            ));
        }
    }
    Ok(())
}
