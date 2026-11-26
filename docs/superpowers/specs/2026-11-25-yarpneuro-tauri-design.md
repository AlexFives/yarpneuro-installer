# YarpNeuro installer Tauri migration

## Intent

Replace the GPUI shell because repeated Windows launch failures have made its current release path unreliable. Keep the installer behavior in Rust and move only the desktop presentation and event handling to Tauri 2.

## Approaches

- Keep GPUI and rebuild Windows with MSVC: smallest source change, but keeps the pre-1.0 GPU UI stack and does not remove its runtime risk.
- Tauri 2 with a static HTML/CSS/JavaScript frontend: selected. Reuse the `src/installer` Rust modules, expose one narrow configure command, and build Windows targets with MSVC. Windows 11 supplies WebView2; other platforms use their system webview.
- Slint software renderer: not selected because its current software text renderer is limited to western scripts, which is unsuitable for the Russian UI.

## Goals and constraints

- Preserve the four target checkboxes, masked YarpNeuro key, configure action, busy state, and per-target result report.
- Preserve existing Rust configuration logic, protected key files, and embedded `yarpneuro-imagegen` resources.
- Keep the light Russian interface and Windows GUI subsystem.
- Keep the frontend static and local; do not add a JavaScript framework, network-loaded assets, filesystem plugin, or shell plugin.
- Do not persist the entered API key in browser storage or logs. Clear the input after each configure attempt.
- Build Windows x64 and ARM64 with MSVC targets; do not use the MinGW cross-link used by the failing build.

## Architecture

The existing Rust crate becomes the Tauri application. `frontend/` contains `index.html`, CSS, and plain JavaScript, embedded through `frontendDist`. A single registered Rust command validates the selection and key, runs `installer::configure` off the UI thread, and returns a serializable `InstallReport`. The frontend has access only to that command and Tauri's core IPC API; no Tauri filesystem or shell plugin is enabled.

GitHub Actions builds native executables on hosted runners for Windows x64 and ARM64, macOS x64 and ARM64, and Linux x64 and ARM64. It uploads one artifact per target for 30 days; it does not create a release or tag.

## Validation

- Host build, formatting, JavaScript syntax, and workflow checks pass.
- GitHub Actions compiles each native target and uploads its executable artifact.
- Windows targets use MSVC and retain GUI subsystem metadata.
- First Windows launch check uses the Tauri shell before relying on it to write client configuration; then verify the complete form on Windows 11 ARM.

## Non-goals

- No changes to the installer targets, gateway endpoints, configuration formats, or credential storage policy.
- No automatic changes to ChatGPT, Claude, Codex, or Claude Code configuration until the user submits the form.
- No signing, publishing, or Drive upload as part of the UI-framework migration.
