#[cfg(windows)]
use super::super::credentials;
use super::Target;
use std::process::{Command, Stdio};

pub(super) fn check_closed(target: Target) -> Result<(), String> {
    if target == Target::ClaudeCode || !processes_running(target)? {
        return Ok(());
    }
    Err(match target {
        Target::Codex => "ChatGPT Desktop или Codex CLI ещё запущен.",
        Target::CodexCli => "Codex CLI или ChatGPT Desktop ещё запущен.",
        Target::ClaudeDesktop => "Claude Desktop ещё запущен.",
        Target::ClaudeCode => unreachable!(),
    }
    .into())
}

pub(super) fn close_application(target: Target) -> Result<(), String> {
    if target == Target::ClaudeCode {
        return Ok(());
    }

    #[cfg(windows)]
    close_windows_processes(target)?;
    #[cfg(unix)]
    close_unix_processes(target)?;

    std::thread::sleep(std::time::Duration::from_millis(250));
    if processes_running(target)? {
        return Err(
            "Не удалось полностью закрыть приложение. Закройте его вручную и повторите проверку."
                .into(),
        );
    }
    Ok(())
}

#[cfg(unix)]
fn process_patterns(target: Target) -> &'static [&'static str] {
    match target {
        Target::Codex | Target::CodexCli => &["ChatGPT", "Codex", "codex"],
        Target::ClaudeDesktop => &["Claude", "claude-desktop"],
        Target::ClaudeCode => &[],
    }
}

#[cfg(unix)]
fn processes_running(target: Target) -> Result<bool, String> {
    for pattern in process_patterns(target) {
        let output = Command::new("pgrep")
            .args(["-f", pattern])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .map_err(|_| "Не удалось проверить процессы приложения.".to_string())?;
        match output.status.code() {
            Some(0) if !output.stdout.is_empty() => return Ok(true),
            Some(1) => (),
            _ => return Err("Не удалось проверить процессы приложения.".into()),
        }
    }
    Ok(false)
}

#[cfg(unix)]
fn close_unix_processes(target: Target) -> Result<(), String> {
    for pattern in process_patterns(target) {
        let status = Command::new("pkill")
            .args(["-f", pattern])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| "Не удалось закрыть процессы приложения.".to_string())?;
        if !matches!(status.code(), Some(0 | 1)) {
            return Err("Не удалось закрыть процессы приложения.".into());
        }
    }
    Ok(())
}

#[cfg(windows)]
fn process_pattern(target: Target) -> Option<&'static str> {
    match target {
        Target::Codex | Target::CodexCli => Some(r"^(chatgpt|codex)( helper.*)?\.exe$"),
        Target::ClaudeDesktop => Some(r"^(claude|claude-desktop)( helper.*)?\.exe$"),
        Target::ClaudeCode => None,
    }
}

#[cfg(windows)]
fn run_windows_process_command(script: &str) -> Result<std::process::ExitStatus, String> {
    let mut command = Command::new("powershell.exe");
    credentials::suppress_console_window(&mut command);
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "Не удалось проверить процессы приложения.".to_string())
}

#[cfg(windows)]
fn processes_running(target: Target) -> Result<bool, String> {
    let Some(pattern) = process_pattern(target) else {
        return Ok(false);
    };
    let script = format!(
        "$ErrorActionPreference = 'Stop'; try {{ $found = @(Get-CimInstance Win32_Process -ErrorAction Stop | Where-Object {{ $_.Name -match '{pattern}' }}).Count -gt 0; if ($found) {{ exit 0 }} else {{ exit 1 }} }} catch {{ exit 2 }}"
    );
    match run_windows_process_command(&script)?.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err("Не удалось проверить процессы приложения.".into()),
    }
}

#[cfg(windows)]
fn close_windows_processes(target: Target) -> Result<(), String> {
    let Some(pattern) = process_pattern(target) else {
        return Ok(());
    };
    let script = format!(
        "$ErrorActionPreference = 'Stop'; try {{ $processes = @(Get-CimInstance Win32_Process -ErrorAction Stop | Where-Object {{ $_.Name -match '{pattern}' }}); foreach ($process in $processes) {{ & taskkill.exe /PID $process.ProcessId /T /F 2>$null | Out-Null }}; exit 0 }} catch {{ exit 2 }}"
    );
    if !run_windows_process_command(&script)?.success() {
        return Err("Не удалось закрыть процессы приложения.".into());
    }
    Ok(())
}
