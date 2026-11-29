mod claude_code;
mod claude_desktop;
mod codex;
mod credentials;
mod gateway;
mod launch;
mod preflight;

pub use gateway::GatewayError;
pub use preflight::{
    Action, CheckId, CheckResult, CheckSpec, Target, allowed_help_url, list_checks, run_check,
    validate_all,
};

pub fn close_application(target: Target) -> Result<(), String> {
    preflight::close_application(target)
}

pub fn launch_application(target: Target, executable: Option<&str>) -> Result<(), String> {
    launch::launch_application(target, executable)
}

const CLAUDE_MODELS: [&str; 3] = [
    "anthropic/claude-opus-5-5",
    "anthropic/claude-sonnet-5-5",
    "anthropic/claude-haiku-5-5",
];

pub fn validate_key(key: &str) -> Result<(), GatewayError> {
    if key.trim().is_empty() || key.trim() != key || key.chars().any(char::is_control) {
        return Err(GatewayError::InvalidKey);
    }
    gateway::fetch_models(key).map(|_| ())
}

use credentials::Credentials;

#[derive(Clone, Copy, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetSelection {
    pub chatgpt_desktop: bool,
    pub claude_desktop: bool,
    pub codex_cli: bool,
    pub claude_code_cli: bool,
}

impl TargetSelection {
    pub fn any(self) -> bool {
        self.count() > 0
    }

    pub fn count(self) -> usize {
        [
            self.chatgpt_desktop,
            self.claude_desktop,
            self.codex_cli,
            self.claude_code_cli,
        ]
        .into_iter()
        .filter(|enabled| *enabled)
        .count()
    }
}

#[derive(serde::Serialize)]
pub struct InstallItem {
    pub target: &'static str,
    pub success: bool,
    pub message: String,
}

#[derive(serde::Serialize)]
pub struct InstallReport {
    pub items: Vec<InstallItem>,
}

impl InstallReport {
    pub fn single_error(message: &str) -> Self {
        Self {
            items: vec![InstallItem {
                target: "Проверка",
                success: false,
                message: message.to_string(),
            }],
        }
    }

    fn add(&mut self, target: &'static str, result: anyhow_like::Result<String>) {
        match result {
            Ok(message) => self.items.push(InstallItem {
                target,
                success: true,
                message,
            }),
            Err(message) => self.items.push(InstallItem {
                target,
                success: false,
                message,
            }),
        }
    }
}

mod anyhow_like {
    pub type Result<T> = std::result::Result<T, String>;
}

pub fn configure(
    selection: TargetSelection,
    key: String,
    executable: Option<String>,
) -> InstallReport {
    let mut report = InstallReport { items: Vec::new() };
    let credentials = match Credentials::new() {
        Ok(credentials) => credentials,
        Err(error) => {
            for (selected, label) in selected_targets(selection) {
                if selected {
                    report.add(label, Err(error.clone()));
                }
            }
            return report;
        }
    };

    if selection.chatgpt_desktop || selection.codex_cli {
        let target_result = codex::configure(selection, &credentials, &key, executable.as_deref());
        let result = target_result.map(|_| {
            "провайдер YarpNeuro настроен для локального Codex; перезапустите приложение"
                .to_string()
        });
        if selection.chatgpt_desktop {
            report.add("ChatGPT Desktop", result.clone());
        }
        if selection.codex_cli {
            report.add("Codex CLI", result);
        }
    }

    if selection.claude_desktop {
        let result = claude_desktop::configure(&credentials, &key);
        report.add("Claude Desktop", result);
    }

    if selection.claude_code_cli {
        let result = claude_code::configure(&credentials, &key);
        report.add("Claude Code CLI", result);
    }

    report
}

pub fn restore(selection: TargetSelection) -> InstallReport {
    let mut report = InstallReport { items: Vec::new() };
    if !selection.any() {
        return InstallReport::single_error("Выберите хотя бы одно приложение.");
    }
    let credentials = match Credentials::new() {
        Ok(credentials) => credentials,
        Err(error) => {
            for (selected, label) in selected_targets(selection) {
                if selected {
                    report.add(label, Err(error.clone()));
                }
            }
            return report;
        }
    };

    if selection.chatgpt_desktop || selection.codex_cli {
        let result = codex::restore(&credentials)
            .map(|_| "предыдущая конфигурация Codex восстановлена".to_string());
        if selection.chatgpt_desktop {
            report.add("ChatGPT Desktop", result.clone());
        }
        if selection.codex_cli {
            report.add("Codex CLI", result);
        }
    }

    if selection.claude_desktop {
        report.add("Claude Desktop", claude_desktop::restore(&credentials));
    }
    if selection.claude_code_cli {
        report.add("Claude Code CLI", claude_code::restore(&credentials));
    }
    report
}

fn selected_targets(selection: TargetSelection) -> [(bool, &'static str); 4] {
    [
        (selection.chatgpt_desktop, "ChatGPT Desktop"),
        (selection.claude_desktop, "Claude Desktop"),
        (selection.codex_cli, "Codex CLI"),
        (selection.claude_code_cli, "Claude Code CLI"),
    ]
}
