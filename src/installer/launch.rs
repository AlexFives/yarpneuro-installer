use super::preflight::{self, Target};
#[cfg(target_os = "macos")]
use std::process::Stdio;
use std::{path::Path, process::Command};

pub fn launch_application(target: Target, executable: Option<&str>) -> Result<(), String> {
    if target == Target::CodexCli {
        let path = preflight::resolve_cli_executable(target, executable)?;
        return launch_in_terminal(&path);
    }
    if let Some(path) = preflight::resolve_desktop_executable(target) {
        #[cfg(windows)]
        if is_windows_store_app(&path) {
            if let Some(app_id) = preflight::resolve_desktop_app_id(target) {
                return Command::new("explorer.exe")
                    .arg(format!("shell:AppsFolder\\{app_id}"))
                    .spawn()
                    .map(|_| ())
                    .map_err(|_| "Не удалось открыть приложение.".into());
            }
        }
        return launch_desktop(&path);
    }
    if target == Target::Codex {
        return Err("ChatGPT Desktop не найден.".into());
    }
    let path = preflight::resolve_cli_executable(target, executable)?;
    launch_in_terminal(&path)
}

#[cfg(windows)]
fn is_windows_store_app(executable: &Path) -> bool {
    executable
        .to_string_lossy()
        .to_ascii_lowercase()
        .contains("\\windowsapps\\")
}

fn launch_desktop(executable: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let app = executable
            .ancestors()
            .find(|path| path.extension().is_some_and(|extension| extension == "app"))
            .unwrap_or(executable);
        return Command::new("open")
            .arg("-a")
            .arg(app)
            .spawn()
            .map(|_| ())
            .map_err(|_| "Не удалось открыть приложение.".into());
    }
    #[cfg(not(target_os = "macos"))]
    Command::new(executable)
        .spawn()
        .map(|_| ())
        .map_err(|_| "Не удалось открыть приложение.".into())
}

#[cfg(windows)]
fn launch_in_terminal(executable: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    let is_script = executable
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "cmd" | "bat"));
    let mut command = if is_script {
        let mut command = Command::new("cmd.exe");
        command.arg("/C").arg(executable);
        command
    } else {
        Command::new(executable)
    };
    if let Some(home) = std::env::var_os("USERPROFILE") {
        command.current_dir(home);
    }
    command
        .creation_flags(0x00000010)
        .spawn()
        .map(|_| ())
        .map_err(|_| "Не удалось открыть терминал для приложения.".into())
}

#[cfg(target_os = "macos")]
fn launch_in_terminal(executable: &Path) -> Result<(), String> {
    let path = executable
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let script = format!(
        "set targetPath to quoted form of \"{path}\"\ntell application \"Terminal\" to do script \"exec \" & targetPath\ntell application \"Terminal\" to activate"
    );
    let status = Command::new("osascript")
        .args(["-e", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "Не удалось открыть Terminal для приложения.".to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("Не удалось запустить приложение в Terminal.".into())
    }
}

#[cfg(target_os = "linux")]
fn launch_in_terminal(executable: &Path) -> Result<(), String> {
    let terminals: [(&str, &[&str]); 5] = [
        ("x-terminal-emulator", &["-e"]),
        ("gnome-terminal", &["--"]),
        ("konsole", &["-e"]),
        ("xfce4-terminal", &["--command"]),
        ("xterm", &["-e"]),
    ];
    for (terminal, args) in terminals {
        let mut command = Command::new(terminal);
        command.args(args).arg(executable);
        if let Some(home) = std::env::var_os("HOME") {
            command.current_dir(home);
        }
        match command.spawn() {
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("Не удалось открыть терминал для приложения.".into()),
        }
    }
    Err("Не найдено приложение терминала для запуска CLI.".into())
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn launch_in_terminal(_executable: &Path) -> Result<(), String> {
    Err("Запуск CLI в терминале не поддерживается на этой платформе.".into())
}
