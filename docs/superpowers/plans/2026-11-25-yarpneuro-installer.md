# YarpNeuro Installer Implementation Plan

> **For agentic workers:** Implement this plan in the current checkout. Keep the four client targets independently reportable and preserve the configuration contracts in the source archive.

**Goal:** Replace the YarpNeuro setup scripts with a cross-platform Rust desktop installer for ChatGPT Desktop, Claude Desktop, Codex CLI, and Claude Code CLI.

**Architecture:** GPUI Kit 0.10 provides the native white desktop UI. A typed installer layer stores the virtual key in owner-only files, then applies platform-aware configuration edits without executing the archived setup scripts. ChatGPT Desktop and Codex CLI share one Codex app-server configuration and credential file; Claude Desktop and Claude Code retain separate profiles and credentials.

**Tech Stack:** Rust stable, GPUI Kit 0.10.0, serde_json, uuid, standard process and filesystem APIs.

**Spec:** `README.md` and the recovered archive at `/home/alexfives/projects/my/yarpneuro-desktop-setup.zip`.

## Global Constraints

- Support Windows, macOS, and Linux from one Rust codebase.
- Use `https://neuro.tfcp.ru/v1` with the Responses API for Codex and `https://neuro.tfcp.ru/anthropic` for Claude.
- Preserve unrelated settings, existing profiles, authentication, history, skills, plugins, and MCP configuration.
- Keep API keys out of provider configuration and logs; store separate protected key files under `.yarpneuro-desktop`.
- ChatGPT Desktop and Codex CLI share Codex configuration; ordinary Chat and cloud Work remain outside this local route.
- Use a forced light theme and the Windows GUI subsystem; do not launch a console window with the app.
- Do not execute the archived shell or PowerShell setup scripts.
- Do not add or run tests unless requested; run formatting and host compile checks.

## Review Focus

- Existing JSON/TOML files with unknown fields or malformed content.
- Existing symlinks or non-regular files at configuration and credential paths.
- Apps still running while their configuration is updated.
- Conflicting provider environment variables that override saved settings.
- Repeated installs that must update the YarpNeuro profile without duplicating profiles or model entries.

## File Structure

- `src/main.rs`: GUI entry point and helper dispatch.
- `src/app.rs`: GPUI view, target selection, masked key input, progress and result rows.
- `src/installer/mod.rs`: target grouping, app-state checks, and per-target dispatch.
- `src/installer/credentials.rs`: protected credential paths, validation, atomic writes, helper output.
- `src/installer/codex.rs`: Codex app-server discovery/RPC, provider/model catalog updates, and image skill setup.
- `src/installer/claude_desktop.rs`: Claude profile library merge and activation.
- `src/installer/claude_code.rs`: preserving `settings.json` merge for Claude Code.
- `resources/yarpneuro-imagegen/`: image-generation skill assets copied to Codex skills when Codex is selected.
- `README.md`: build instructions, target behavior, and platform caveats.

## Tasks

### 1. Create the native shell

- Add GPUI Kit and configuration dependencies to `Cargo.toml`.
- Implement the white GPUI window with four checkboxes, a masked API key field, a disabled-while-running Configure button, and per-target status.
- Add the Windows GUI subsystem attribute and dispatch helper mode before GUI startup.
- Check with `cargo fmt --all -- --check` and `cargo check`.

### 2. Implement credentials and Claude targets

- Save independent `claude`, `chatgpt`, and `claude-code` key files under `.yarpneuro-desktop`, with atomic replacement and platform-private permissions.
- Merge Claude Code environment/model/helper fields into `settings.json` while preserving unrelated values.
- Create or reuse the YarpNeuro Claude Desktop profile, update its metadata and selected state atomically, and preserve other profiles.
- Check with `cargo fmt --all -- --check` and `cargo check`.

### 3. Implement the shared Codex target

- Resolve ChatGPT Desktop's bundled Codex engine or Codex CLI, enforce the archive's minimum version, and use line-oriented app-server requests.
- Preserve the selected model and current catalog, configure the YarpNeuro Responses provider, write a protected catalog, and verify the effective settings.
- Install the YarpNeuro image skill and disable built-in image generation only for the selected local Codex route.
- Report ChatGPT Desktop and Codex CLI separately while applying their shared settings once.
- Check with `cargo fmt --all -- --check` and `cargo check`.

### 4. Document and finish

- Document first-run prerequisites, local versus cloud scope, credential storage, and expected app restarts in `README.md`.
- Run formatting and a host compilation check; inspect the new Git repository status without committing.
