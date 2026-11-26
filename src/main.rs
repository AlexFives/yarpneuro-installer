#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod installer;

use installer::{InstallReport, TargetSelection};

#[tauri::command]
async fn configure_installer(selection: TargetSelection, key: String) -> InstallReport {
    if key.trim().is_empty() || key.trim() != key {
        return InstallReport::single_error("Введите ключ без пробелов в начале и конце.");
    }
    if !selection.any() {
        return InstallReport::single_error("Выберите хотя бы одно приложение.");
    }

    match tauri::async_runtime::spawn_blocking(move || installer::configure(selection, key)).await {
        Ok(report) => report,
        Err(_) => InstallReport::single_error(
            "Не удалось выполнить настройку. Закройте установщик и попробуйте снова.",
        ),
    }
}

#[tauri::command]
async fn restore_configuration(selection: TargetSelection) -> InstallReport {
    if !selection.any() {
        return InstallReport::single_error("Выберите хотя бы одно приложение.");
    }

    match tauri::async_runtime::spawn_blocking(move || installer::restore(selection)).await {
        Ok(report) => report,
        Err(_) => InstallReport::single_error(
            "Не удалось восстановить конфигурацию. Закройте установщик и попробуйте снова.",
        ),
    }
}

fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            configure_installer,
            restore_configuration
        ])
        .run(tauri::generate_context!())
}
