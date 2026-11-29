mod applications;
mod configuration;
mod policy;
mod processes;

use super::{claude_code, codex};
use applications::{check_helpers, check_installed};
use configuration::{check_access, check_backup, check_configuration, check_models};
use policy::{check_claude_code_policy, check_desktop_policy};
use processes::check_closed;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Target {
    Codex,
    CodexCli,
    ClaudeDesktop,
    ClaudeCode,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Install,
    Restore,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CheckId {
    Installed,
    Closed,
    Policy,
    Environment,
    Protocol,
    Configuration,
    Access,
    Models,
    Helpers,
    Backup,
}

#[derive(Serialize)]
pub struct CheckSpec {
    id: CheckId,
    title: &'static str,
}

#[derive(Serialize)]
struct HelpLink {
    label: &'static str,
    url: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub success: bool,
    pub message: Option<String>,
    pub solution: Option<String>,
    links: Vec<HelpLink>,
    allow_executable: bool,
    allow_close: bool,
}

const CHATGPT_URL: &str = "https://chatgpt.com/download/";
const CODEX_URL: &str = "https://github.com/openai/codex#installing-and-running-codex-cli";
const CLAUDE_DESKTOP_URL: &str = "https://claude.com/download";
const CLAUDE_LINUX_URL: &str = "https://code.claude.com/docs/en/desktop-linux";
const CLAUDE_CODE_URL: &str = "https://code.claude.com/docs/en/setup#install-claude-code";

pub fn allowed_help_url(url: &str) -> bool {
    [
        CHATGPT_URL,
        CODEX_URL,
        CLAUDE_DESKTOP_URL,
        CLAUDE_LINUX_URL,
        CLAUDE_CODE_URL,
    ]
    .contains(&url)
}

pub fn list_checks(target: Target, action: Action) -> Vec<CheckSpec> {
    let mut checks = Vec::new();
    let mut add = |id, title| checks.push(CheckSpec { id, title });
    if action == Action::Install {
        add(CheckId::Installed, "Приложение и версия");
    }
    if target != Target::ClaudeCode {
        add(CheckId::Closed, "Приложение закрыто");
    }
    if target == Target::ClaudeDesktop
        || (target == Target::ClaudeCode && action == Action::Install)
    {
        add(CheckId::Policy, "Настройки приложения доступны");
    }
    if action == Action::Install {
        if target != Target::ClaudeDesktop {
            add(CheckId::Environment, "Окружение приложения");
        }
        if matches!(target, Target::Codex | Target::CodexCli) {
            add(CheckId::Protocol, "Интерфейс настройки Codex");
        }
        add(CheckId::Configuration, "Текущая конфигурация");
    } else {
        add(CheckId::Backup, "Резервная копия");
    }
    add(CheckId::Access, "Доступ к файлам");
    if action == Action::Install {
        add(CheckId::Helpers, "Системные компоненты");
        add(CheckId::Models, "Модели YarpNeuro");
    }
    checks
}

pub fn run_check(
    target: Target,
    action: Action,
    id: CheckId,
    key: Option<&str>,
    executable: Option<&str>,
) -> CheckResult {
    if !list_checks(target, action)
        .iter()
        .any(|check| check.id == id)
    {
        return failure(
            "Эта проверка недоступна для выбранного действия.".into(),
            "Вернитесь назад и повторите выбор приложения.",
            vec![],
            false,
            false,
        );
    }
    let result = match id {
        CheckId::Installed => check_installed(target, executable),
        CheckId::Closed => check_closed(target),
        CheckId::Policy => match target {
            Target::ClaudeDesktop => check_desktop_policy(),
            Target::ClaudeCode => check_claude_code_policy(),
            Target::Codex | Target::CodexCli => Ok(()),
        },
        CheckId::Environment => match target {
            Target::Codex | Target::CodexCli => codex::check_environment(),
            Target::ClaudeCode => claude_code::check_environment(),
            Target::ClaudeDesktop => Ok(()),
        },
        CheckId::Protocol => match target {
            Target::Codex => codex::check_protocol(executable),
            Target::CodexCli => codex::check_cli_protocol(executable),
            Target::ClaudeDesktop | Target::ClaudeCode => {
                Err("Проверка протокола Codex недоступна для выбранного приложения.".into())
            }
        },
        CheckId::Configuration => check_configuration(target),
        CheckId::Access => check_access(target, action),
        CheckId::Models => check_models(target, key),
        CheckId::Helpers => check_helpers(target),
        CheckId::Backup => check_backup(target),
    };
    match result {
        Ok(()) => CheckResult {
            success: true,
            message: None,
            solution: None,
            links: vec![],
            allow_executable: false,
            allow_close: false,
        },
        Err(message) => {
            let allow_close = id == CheckId::Closed && message.contains("запущен");
            let solution = match id {
                CheckId::Installed
                    if target == Target::Codex && message == "ChatGPT Desktop не найден." =>
                {
                    "Установите ChatGPT Desktop по ссылке и повторите проверку."
                }
                CheckId::Installed if target == Target::Codex => {
                    "Установите ChatGPT Desktop. Если приложение установлено, но не найден компонент Codex, укажите путь к нему и повторите проверки."
                }
                CheckId::Installed if target == Target::CodexCli => {
                    "Установите Codex CLI или укажите путь к его исполняемому файлу и повторите проверки."
                }
                CheckId::Installed => {
                    "Установите или обновите приложение. Если оно уже установлено, укажите путь к исполняемому файлу и повторите проверки."
                }
                CheckId::Closed if message.to_lowercase().contains("не удалось") => {
                    "Проверьте доступность системного средства просмотра процессов и перезапустите установщик."
                }
                CheckId::Closed if target == Target::Codex => {
                    "Нажмите «Закрыть приложение», чтобы завершить ChatGPT и связанные процессы Codex, затем повторите проверку."
                }
                CheckId::Closed if target == Target::CodexCli => {
                    "Нажмите «Закрыть приложение», чтобы завершить Codex CLI и ChatGPT, использующие общие настройки, затем повторите проверку."
                }
                CheckId::Closed => {
                    "Нажмите «Закрыть приложение», чтобы завершить Claude Desktop и связанные фоновые процессы, затем повторите проверку."
                }
                CheckId::Policy => {
                    "Проверьте конфигурацию приложения или обратитесь к администратору. При управляемом профиле настройте его вручную."
                }
                CheckId::Environment => {
                    "Уберите конфликтующую переменную в настройках окружения и перезапустите установщик и приложение."
                }
                CheckId::Protocol => "Обновите или переустановите Codex, затем повторите проверку.",
                CheckId::Configuration => {
                    "Сохраните копию файла, исправьте настройки или обратитесь за помощью. Установщик не удаляет эти данные."
                }
                CheckId::Access => {
                    "Проверьте место на диске и права текущего пользователя для указанного каталога или обратитесь к администратору."
                }
                CheckId::Models => {
                    "Повторите проверку. Если модель отсутствует, обратитесь к администратору YarpNeuro."
                }
                CheckId::Helpers => {
                    "Восстановите указанный системный компонент или обратитесь к администратору компьютера."
                }
                CheckId::Backup => {
                    "Проверьте учётную запись и каталог настроек. Если копия повреждена или отсутствует, найдите другую копию или обратитесь за помощью."
                }
            };
            let links = if id == CheckId::Installed || id == CheckId::Protocol {
                install_links(target)
            } else {
                vec![]
            };
            failure(
                message,
                solution,
                links,
                id == CheckId::Installed
                    && (target != Target::Codex
                        || applications::desktop_executable(Target::Codex).is_some()),
                allow_close,
            )
        }
    }
}

pub fn close_application(target: Target) -> Result<(), String> {
    processes::close_application(target)
}

pub fn check_application_closed(target: Target) -> Result<(), String> {
    check_closed(target)
}

pub fn resolve_desktop_executable(target: Target) -> Option<std::path::PathBuf> {
    applications::desktop_executable(target)
}

pub(super) fn chatgpt_desktop_is_installed() -> bool {
    applications::desktop_executable(Target::Codex).is_some()
}

#[cfg(windows)]
pub fn resolve_desktop_app_id(target: Target) -> Option<String> {
    applications::desktop_app_id(target)
}

pub fn resolve_cli_executable(
    target: Target,
    executable: Option<&str>,
) -> Result<std::path::PathBuf, String> {
    match target {
        Target::CodexCli => codex::resolve_cli_engine_path(executable),
        Target::Codex => Err("У выбранного приложения нет интерфейса командной строки.".into()),
        Target::ClaudeCode => applications::cli_candidates(executable)?
            .into_iter()
            .next()
            .ok_or_else(|| "Claude Code CLI не найден.".into()),
        Target::ClaudeDesktop => {
            Err("У выбранного приложения нет интерфейса командной строки.".into())
        }
    }
}

pub fn validate_all(
    target: Target,
    action: Action,
    key: Option<&str>,
    executable: Option<&str>,
) -> Result<(), String> {
    for check in list_checks(target, action) {
        let result = run_check(target, action, check.id, key, executable);
        if !result.success {
            return Err(format!(
                "{} {}",
                result.message.unwrap_or_default(),
                result.solution.unwrap_or_default()
            ));
        }
    }
    Ok(())
}

fn failure(
    message: String,
    solution: &str,
    links: Vec<HelpLink>,
    allow_executable: bool,
    allow_close: bool,
) -> CheckResult {
    CheckResult {
        success: false,
        message: Some(message),
        solution: Some(solution.into()),
        links,
        allow_executable,
        allow_close,
    }
}

fn install_links(target: Target) -> Vec<HelpLink> {
    match target {
        Target::Codex => vec![HelpLink {
            label: "Установить ChatGPT Desktop",
            url: CHATGPT_URL,
        }],
        Target::CodexCli => vec![HelpLink {
            label: "Установить Codex CLI",
            url: CODEX_URL,
        }],
        Target::ClaudeDesktop => vec![HelpLink {
            label: "Установить Claude Desktop",
            url: if cfg!(target_os = "linux") {
                CLAUDE_LINUX_URL
            } else {
                CLAUDE_DESKTOP_URL
            },
        }],
        Target::ClaudeCode => vec![HelpLink {
            label: "Установить Claude Code CLI",
            url: CLAUDE_CODE_URL,
        }],
    }
}

#[cfg(test)]
mod tests;
