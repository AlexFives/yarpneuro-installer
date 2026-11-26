# YarpNeuro Installer Tauri Migration Implementation Plan

> **For agentic workers:** Implement this plan task-by-task. Keep the existing Rust installer modules and do not push or publish artifacts unless requested.

**Goal:** Replace the GPUI desktop shell with a Tauri 2 application while preserving the installer behavior.

**Architecture:** Use a local static HTML/CSS/JavaScript frontend bundled with Tauri. Keep the configuration operations in `src/installer`, expose one narrow IPC command, and use native GitHub Actions runners to build and upload each supported platform artifact.

**Tech Stack:** Rust, Tauri 2, plain HTML/CSS/JavaScript, serde.

**Spec:** `docs/superpowers/specs/2026-11-25-yarpneuro-tauri-design.md`

## Global Constraints

- Preserve ChatGPT Desktop, Claude Desktop, Codex CLI, and Claude Code CLI configuration behavior.
- Keep the Russian white interface, password-masked key input, and per-target result messages.
- Never persist the API key in frontend storage or log it.
- Use no remote frontend assets and no shell/filesystem plugins.
- Build Windows x64 and ARM64, macOS x64 and ARM64, and Linux x64 and ARM64 with native GitHub-hosted runners.
- Upload workflow artifacts with 30-day retention; do not publish a release or tag.

## Review Focus

- Blank or whitespace-padded API key: reject before writing credentials.
- Empty target selection: show validation feedback and perform no configuration.
- Long configuration operation: keep the window responsive and disable repeated submission.
- Frontend command rejection: clear the key and show a useful error without logging its value.
- Windows launch: retain GUI subsystem and test the Tauri shell before applying client settings.

---

### Task 1: Add Tauri application bootstrap

**Files:**
- Modify: `Cargo.toml`
- Create: `build.rs`
- Create: `tauri.conf.json`
- Modify: `src/main.rs`

- [x] Replace `gpui-kit` with Tauri 2 and direct serde serialization support.
- [x] Add `tauri_build::build()` and configure `frontendDist`, the centered 720x760 main window, minimum 600x680 bounds, Windows GUI subsystem, and restrictive local-only CSP with Tauri IPC allowed.
- [x] Register only the installer command; add no Tauri filesystem, shell, dialog, or network plugins.

### Task 2: Add the typed Rust command boundary

**Files:**
- Modify: `src/installer/mod.rs`
- Modify: `src/main.rs`

- [x] Derive serde `Deserialize` for `TargetSelection` and `Serialize` for `InstallReport` / `InstallItem`, using camelCase for selection fields.
- [x] Add `configure_installer(selection, key)` to validate inputs and invoke `installer::configure` on Tauri's blocking worker pool.
- [x] Convert command worker failures to a user-visible `InstallReport::single_error` without logging the key.

### Task 3: Replace the GPUI screen with the local web frontend

**Files:**
- Delete: `src/app.rs`
- Create: `frontend/index.html`
- Create: `frontend/styles.css`
- Create: `frontend/app.js`
- Modify: `tauri.conf.json`

- [x] Recreate the current white Russian UI, four target checkboxes, masked key entry, configure button, running state, and per-target result list.
- [x] Call only `window.__TAURI__.core.invoke('configure_installer', ...)`; do not write the key to local/session storage or the console.
- [x] Clear the key input in a `finally` path and announce result changes through an `aria-live` region.

### Task 4: Update project instructions and verify the migration

**Files:**
- Modify: `README.md`

- [x] Replace GPUI-specific setup notes with Tauri build notes, including the Windows MSVC x64 and ARM64 targets.
- [x] Run `cargo fmt --all -- --check` and `cargo check` on the available host target.
- [x] Inspect the final diff and confirm no installer behavior modules or embedded skill resources were removed.
- [x] Record that native Windows runtime validation still requires a Windows 11 ARM launch.

### Task 5: Build all platform artifacts on GitHub Actions

**Files:**
- Create: `.github/workflows/build.yml`
- Modify: `README.md`

- [x] Build six native target combinations: Windows, macOS, and Linux, each on x64 and ARM64 runners.
- [x] Archive Unix binaries to preserve executable permissions and upload all artifacts for 30 days.
- [x] Lint the workflow and document where artifacts appear.
