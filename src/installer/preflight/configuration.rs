use super::super::{
    CLAUDE_MODELS, claude_code, claude_desktop, codex,
    credentials::{self, Credentials},
    gateway,
};
use super::{Action, Target};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

fn target_dir(target: Target) -> Result<PathBuf, String> {
    match target {
        Target::Codex | Target::CodexCli => codex::codex_home(),
        Target::ClaudeDesktop => Ok(claude_desktop::app_config_dir()?.join("Claude-3p")),
        Target::ClaudeCode => claude_code::config_dir(),
    }
}

pub(super) fn check_configuration(target: Target) -> Result<(), String> {
    let dir = target_dir(target)?;
    credentials::refuse_symlink(&dir)?;
    match target {
        Target::Codex | Target::CodexCli => {
            let path = dir.join("config.toml");
            credentials::refuse_symlink(&path)?;
            if path.exists() {
                let content = fs::read_to_string(&path)
                    .map_err(|_| format!("Не удалось прочитать {}", path.display()))?;
                let config = content
                    .parse::<toml::Value>()
                    .map_err(|_| format!("Файл {} содержит некорректный TOML.", path.display()))?;
                if let Some(path) = config
                    .get("model_catalog_json")
                    .and_then(toml::Value::as_str)
                    .filter(|path| !path.is_empty())
                {
                    let path = Path::new(path);
                    if !path.is_absolute() {
                        return Err("Путь к каталогу моделей Codex должен быть абсолютным.".into());
                    }
                    let data = fs::read(path).map_err(|_| {
                        format!("Не удалось прочитать каталог моделей {}", path.display())
                    })?;
                    if data.len() > 16 * 1024 * 1024
                        || serde_json::from_slice::<serde_json::Value>(&data).is_err()
                    {
                        return Err(format!(
                            "Каталог моделей {} повреждён или слишком велик.",
                            path.display()
                        ));
                    }
                }
            }
            credentials::refuse_symlink(&dir.join("auth.json"))
        }
        Target::ClaudeCode => {
            let path = dir.join("settings.json");
            let settings = credentials::read_json_object(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            if settings.get("env").is_some_and(|value| !value.is_object()) {
                return Err(format!(
                    "Поле env в {} должно быть объектом.",
                    path.display()
                ));
            }
            if settings
                .get("env")
                .and_then(|value| value.get("ANTHROPIC_CUSTOM_HEADERS"))
                .is_some_and(|value| !value.is_string())
            {
                return Err("ANTHROPIC_CUSTOM_HEADERS должен быть строкой.".into());
            }
            Ok(())
        }
        Target::ClaudeDesktop => claude_desktop::inspect_configuration(),
    }
}

pub(super) fn check_access(target: Target, action: Action) -> Result<(), String> {
    let root = credentials::home_dir()?.join(".yarpneuro-desktop");
    let kind = match target {
        Target::Codex | Target::CodexCli => credentials::KeyKind::Codex,
        Target::ClaudeDesktop => credentials::KeyKind::ClaudeDesktop,
        Target::ClaudeCode => credentials::KeyKind::ClaudeCode,
    };
    let (key, helper) = credentials::key_helper_paths(&root, kind)?;
    let backup_name = match target {
        Target::Codex | Target::CodexCli => "codex",
        Target::ClaudeDesktop => "claude-desktop",
        Target::ClaudeCode => "claude-code",
    };
    credentials::refuse_symlinks_within(
        &root,
        &root.join("backups").join(format!("{backup_name}.json")),
    )?;
    if action == Action::Install {
        credentials::refuse_symlinks_within(&root, &key)?;
        if target != Target::ClaudeCode {
            credentials::refuse_symlinks_within(&root, &helper)?;
        }
        let target_root = target_dir(target)?;
        let paths: &[&str] = match target {
            Target::Codex | Target::CodexCli => &[
                "config.toml",
                "auth.json",
                "skills/yarpneuro-imagegen/SKILL.md",
                "skills/yarpneuro-imagegen/scripts/generate.sh",
                "skills/yarpneuro-imagegen/scripts/generate.ps1",
                "skills/yarpneuro-imagegen/scripts/response.awk",
            ],
            Target::ClaudeDesktop => &["configLibrary/_meta.json", "claude_desktop_config.json"],
            Target::ClaudeCode => &["settings.json"],
        };
        for path in paths {
            credentials::refuse_symlinks_within(&target_root, &target_root.join(path))?;
        }
    }
    for path in [root, target_dir(target)?] {
        credentials::refuse_symlink(&path)?;
        let mut ancestor = path.as_path();
        while !ancestor.exists() {
            ancestor = ancestor
                .parent()
                .ok_or_else(|| format!("Не удалось определить каталог {}", path.display()))?;
        }
        if !ancestor.is_dir() {
            return Err(format!("{} не является каталогом.", ancestor.display()));
        }
        let probe = ancestor.join(format!(".yarpneuro-check-{}", Uuid::new_v4().simple()));
        let result = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe);
        match result {
            Ok(file) => {
                drop(file);
                fs::remove_file(&probe).map_err(|_| {
                    format!("Не удалось удалить временный файл в {}", ancestor.display())
                })?;
            }
            Err(_) => return Err(format!("Нет доступа к каталогу {}", ancestor.display())),
        }
    }
    Ok(())
}

pub(super) fn check_backup(target: Target) -> Result<(), String> {
    let credentials = Credentials {
        root: credentials::home_dir()?.join(".yarpneuro-desktop"),
    };
    let name = match target {
        Target::Codex | Target::CodexCli => "codex",
        Target::ClaudeDesktop => "claude-desktop",
        Target::ClaudeCode => "claude-code",
    };
    let roots = [target_dir(target)?, credentials.root.clone()];
    credentials::inspect_backup(&credentials, name, name, &roots)
}

pub(super) fn check_models(target: Target, key: Option<&str>) -> Result<(), String> {
    let key = key.ok_or_else(|| "API-ключ не указан.".to_string())?;
    let models = gateway::fetch_models(key).map_err(|error| error.message().to_string())?;
    match target {
        Target::Codex | Target::CodexCli => codex::latest_openai_models(&models).map(|_| ()),
        Target::ClaudeDesktop | Target::ClaudeCode => {
            let missing: Vec<_> = CLAUDE_MODELS
                .iter()
                .filter(|model| !models.iter().any(|item| item == **model))
                .copied()
                .collect();
            if missing.is_empty() {
                Ok(())
            } else {
                Err(format!(
                    "В каталоге отсутствуют модели: {}.",
                    missing.join(", ")
                ))
            }
        }
    }
}
