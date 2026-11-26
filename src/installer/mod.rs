mod claude_code;
mod claude_desktop;
mod codex;
mod credentials;

use credentials::{Credentials, KeyKind};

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

pub fn configure(selection: TargetSelection, key: String) -> InstallReport {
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
        let target_result = credentials
            .store(KeyKind::Codex, &key)
            .and_then(|()| codex::configure(selection, &credentials));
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
        let result = credentials
            .store(KeyKind::ClaudeDesktop, &key)
            .and_then(|()| claude_desktop::configure(&credentials));
        report.add("Claude Desktop", result);
    }

    if selection.claude_code_cli {
        let result = credentials
            .store(KeyKind::ClaudeCode, &key)
            .and_then(|()| claude_code::configure(&credentials));
        report.add("Claude Code CLI", result);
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
