use super::super::claude_desktop;
#[cfg(windows)]
use super::super::credentials;
use super::Target;
use std::process::{Command, Stdio};

pub(super) fn check_closed(target: Target) -> Result<(), String> {
    match target {
        Target::ClaudeDesktop => claude_desktop::ensure_closed(),
        Target::ClaudeCode => Ok(()),
        Target::Codex => {
            #[cfg(unix)]
            for name in ["ChatGPT", "Codex"] {
                let status = Command::new("pgrep")
                    .args(["-x", name])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map_err(|_| {
                        "Не удалось определить, закрыто ли ChatGPT / Codex.".to_string()
                    })?;
                match status.code() {
                    Some(0) => return Err("ChatGPT / Codex ещё запущен.".into()),
                    Some(1) => (),
                    _ => return Err("Не удалось проверить процессы ChatGPT / Codex.".into()),
                }
            }
            #[cfg(windows)]
            for name in ["ChatGPT.exe", "Codex.exe"] {
                let mut command = Command::new("tasklist.exe");
                credentials::suppress_console_window(&mut command);
                let output = command
                    .args(["/FI", &format!("IMAGENAME eq {name}"), "/FO", "CSV", "/NH"])
                    .output()
                    .map_err(|_| "Не удалось проверить процессы ChatGPT / Codex.".to_string())?;
                if !output.status.success() {
                    return Err("Не удалось проверить процессы ChatGPT / Codex.".into());
                }
                if String::from_utf8_lossy(&output.stdout).lines().any(|line| {
                    line.to_ascii_lowercase()
                        .starts_with(&format!("\"{}\"", name.to_ascii_lowercase()))
                }) {
                    return Err("ChatGPT / Codex ещё запущен.".into());
                }
            }
            Ok(())
        }
    }
}
