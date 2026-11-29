use super::policy::conflicts_with_managed_settings;
use super::*;
use std::{env, fs};
use uuid::Uuid;

#[test]
fn managed_policy_detects_provider_overrides_without_blocking_unrelated_settings() {
    let unrelated = serde_json::json!({"permissions": {"deny": ["Read(./.env)"]}});
    let conflict = serde_json::json!({"env": {"ANTHROPIC_BASE_URL": "https://other.example"}});
    assert!(!conflicts_with_managed_settings(&unrelated));
    assert!(conflicts_with_managed_settings(&conflict));
}

#[test]
fn restore_checks_do_not_require_an_installed_client_or_a_key() {
    for target in [
        Target::Codex,
        Target::CodexCli,
        Target::ClaudeDesktop,
        Target::ClaudeCode,
    ] {
        let ids: Vec<_> = list_checks(target, Action::Restore)
            .into_iter()
            .map(|check| check.id)
            .collect();
        assert!(ids.contains(&CheckId::Backup));
        assert!(!ids.contains(&CheckId::Installed));
        assert!(!ids.contains(&CheckId::Models));
    }
}

#[cfg(unix)]
#[test]
fn explicit_claude_executable_must_report_a_cli_version() {
    use std::os::unix::fs::PermissionsExt;
    let root = env::temp_dir().join(format!("yarpneuro-cli-test-{}", Uuid::new_v4().simple()));
    fs::create_dir_all(&root).unwrap();
    let path = root.join("claude");
    fs::write(&path, "#!/bin/sh\nprintf '2.1.332 (Claude Code)\\n'\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(check_installed(Target::ClaudeCode, path.to_str()).is_ok());
    fs::write(&path, "#!/bin/sh\nprintf 'not a cli\\n'\n").unwrap();
    assert!(check_installed(Target::ClaudeCode, path.to_str()).is_err());
    fs::remove_dir_all(root).unwrap();
}
