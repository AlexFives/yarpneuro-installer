#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod installer;

use installer::{Action, CheckId, CheckResult, CheckSpec, InstallReport, Target, TargetSelection};

#[derive(serde::Serialize)]
struct KeyResult {
    success: bool,
    message: Option<String>,
}

#[tauri::command]
async fn validate_api_key(key: String) -> KeyResult {
    match tauri::async_runtime::spawn_blocking(move || installer::validate_key(&key)).await {
        Ok(Ok(())) => KeyResult {
            success: true,
            message: None,
        },
        Ok(Err(error)) => KeyResult {
            success: false,
            message: Some(error.message().into()),
        },
        Err(_) => KeyResult {
            success: false,
            message: Some("Не удалось проверить ключ. Повторите попытку.".into()),
        },
    }
}

#[tauri::command]
fn list_checks(target: Target, action: Action) -> Vec<CheckSpec> {
    installer::list_checks(target, action)
}

#[tauri::command]
async fn run_check(
    target: Target,
    action: Action,
    check_id: CheckId,
    key: Option<String>,
    executable: Option<String>,
) -> Result<CheckResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        installer::run_check(
            target,
            action,
            check_id,
            key.as_deref(),
            executable.as_deref(),
        )
    })
    .await
    .map_err(|_| "Не удалось выполнить проверку.".to_string())
}

#[tauri::command]
async fn close_application(target: Target) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || installer::close_application(target))
        .await
        .map_err(|_| "Не удалось закрыть приложение.".to_string())?
}

#[tauri::command]
fn launch_application(target: Target, executable: Option<String>) -> Result<(), String> {
    installer::launch_application(target, executable.as_deref())
}

fn selection(target: Target) -> TargetSelection {
    match target {
        Target::Codex => TargetSelection {
            chatgpt_desktop: true,
            ..Default::default()
        },
        Target::CodexCli => TargetSelection {
            codex_cli: true,
            ..Default::default()
        },
        Target::ClaudeDesktop => TargetSelection {
            claude_desktop: true,
            ..Default::default()
        },
        Target::ClaudeCode => TargetSelection {
            claude_code_cli: true,
            ..Default::default()
        },
    }
}

#[tauri::command]
async fn configure_installer(
    target: Target,
    key: String,
    executable: Option<String>,
) -> InstallReport {
    match tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = installer::validate_key(&key) {
            return InstallReport::single_error(error.message());
        }
        if let Err(error) =
            installer::validate_all(target, Action::Install, Some(&key), executable.as_deref())
        {
            return InstallReport::single_error(&error);
        }
        installer::configure(selection(target), key, executable)
    })
    .await
    {
        Ok(report) => report,
        Err(_) => InstallReport::single_error(
            "Не удалось выполнить настройку. Закройте установщик и попробуйте снова.",
        ),
    }
}

#[tauri::command]
async fn restore_configuration(target: Target, executable: Option<String>) -> InstallReport {
    match tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) =
            installer::validate_all(target, Action::Restore, None, executable.as_deref())
        {
            return InstallReport::single_error(&error);
        }
        installer::restore(selection(target))
    })
    .await
    {
        Ok(report) => report,
        Err(_) => InstallReport::single_error(
            "Не удалось восстановить конфигурацию. Закройте установщик и попробуйте снова.",
        ),
    }
}

#[tauri::command]
fn open_help_link(url: String) -> Result<(), String> {
    if !installer::allowed_help_url(&url) {
        return Err("Неизвестная ссылка.".into());
    }
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler").arg(&url);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg(&url);
        command
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(&url);
        command
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|_| "Не удалось открыть браузер.".into())
}

fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            validate_api_key,
            list_checks,
            run_check,
            close_application,
            launch_application,
            configure_installer,
            restore_configuration,
            open_help_link
        ])
        .run(tauri::generate_context!())
}
