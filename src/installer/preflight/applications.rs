use super::super::{codex, credentials};
use super::Target;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(super) fn check_installed(target: Target, executable: Option<&str>) -> Result<(), String> {
    match target {
        Target::Codex => {
            if chatgpt_desktop_executable().is_none() {
                return Err("ChatGPT Desktop не найден.".into());
            }
            codex::check_engine(executable)
        }
        Target::CodexCli => codex::check_cli_engine(executable),
        Target::ClaudeCode => {
            let candidates = cli_candidates(executable)?;
            let mut error = "Claude Code CLI не найден.".to_string();
            for path in candidates {
                match check_claude_cli(&path) {
                    Ok(()) => return Ok(()),
                    Err(reason) => error = reason,
                }
            }
            Err(error)
        }
        Target::ClaudeDesktop => {
            if let Some(path) = executable {
                return validate_executable(Path::new(path));
            }
            desktop_executable(Target::ClaudeDesktop)
                .map(|_| ())
                .ok_or_else(|| "Claude Desktop не найден.".into())
        }
    }
}

pub(super) fn desktop_executable(target: Target) -> Option<PathBuf> {
    let candidates = match target {
        Target::Codex => return chatgpt_desktop_executable(),
        Target::CodexCli => return None,
        Target::ClaudeDesktop => desktop_candidates().ok()?,
        Target::ClaudeCode => return None,
    };
    candidates
        .into_iter()
        .find(|path| validate_executable(path).is_ok())
}

fn chatgpt_desktop_executable() -> Option<PathBuf> {
    #[cfg(not(windows))]
    let home = credentials::home_dir().ok()?;
    let mut paths = Vec::new();
    #[cfg(target_os = "macos")]
    paths.extend([
        PathBuf::from("/Applications/ChatGPT.app/Contents/MacOS/ChatGPT"),
        home.join("Applications/ChatGPT.app/Contents/MacOS/ChatGPT"),
    ]);
    #[cfg(target_os = "linux")]
    paths.extend([
        PathBuf::from("/opt/chatgpt/chatgpt"),
        PathBuf::from("/usr/bin/chatgpt"),
        home.join(".local/bin/chatgpt"),
    ]);
    #[cfg(windows)]
    {
        if let Some(application) = windows_chatgpt_application() {
            paths.push(application.executable);
        }
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            paths.push(PathBuf::from(local).join("Programs/ChatGPT/ChatGPT.exe"));
        }
    }
    #[cfg(not(windows))]
    if let Some(path) = resolve_executable(None, &["ChatGPT", "chatgpt"]) {
        paths.push(path);
    }
    paths
        .into_iter()
        .find(|path| validate_executable(path).is_ok())
}

pub(super) fn cli_candidates(explicit: Option<&str>) -> Result<Vec<PathBuf>, String> {
    if let Some(path) = explicit {
        let path = PathBuf::from(path);
        validate_executable(&path)?;
        return Ok(vec![path]);
    }
    let mut directories = vec![credentials::home_dir()?.join(".local/bin")];
    if let Some(path) = env::var_os("PATH") {
        directories.extend(env::split_paths(&path));
    }
    #[cfg(windows)]
    directories.retain(|path| {
        !path
            .to_string_lossy()
            .to_ascii_lowercase()
            .replace('/', "\\")
            .ends_with("\\microsoft\\windowsapps")
    });
    let names: &[&str] = if cfg!(windows) {
        &["claude.exe", "claude.cmd", "claude.bat"]
    } else {
        &["claude"]
    };
    Ok(directories
        .into_iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .filter(|path| validate_executable(path).is_ok())
        .collect())
}

fn check_claude_cli(path: &Path) -> Result<(), String> {
    let mut command = Command::new(path);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    credentials::suppress_console_window(&mut command);
    let mut child = command
        .spawn()
        .map_err(|_| "Claude Code CLI не удалось запустить.".to_string())?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = child
                    .wait_with_output()
                    .map_err(|_| "Не удалось прочитать версию Claude Code CLI.".to_string())?;
                let text = format!(
                    "{} {}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
                if status.success() && text.to_ascii_lowercase().contains("claude code") {
                    return Ok(());
                }
                return Err(format!(
                    "{} не подтвердил версию Claude Code CLI.",
                    path.display()
                ));
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Claude Code CLI не ответил за 10 секунд.".into());
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Не удалось проверить Claude Code CLI.".into());
            }
        }
    }
}

fn desktop_candidates() -> Result<Vec<PathBuf>, String> {
    let home = credentials::home_dir()?;
    let mut paths = Vec::new();
    #[cfg(target_os = "macos")]
    {
        paths.extend([
            PathBuf::from("/Applications/Claude.app/Contents/MacOS/Claude"),
            home.join("Applications/Claude.app/Contents/MacOS/Claude"),
        ]);
    }
    #[cfg(target_os = "linux")]
    {
        paths.extend([
            PathBuf::from("/usr/bin/claude-desktop"),
            PathBuf::from("/opt/Claude/claude-desktop"),
            home.join(".local/bin/claude-desktop"),
        ]);
    }
    #[cfg(windows)]
    {
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            let local = PathBuf::from(local);
            paths.extend([
                local.join("Programs/Claude/Claude.exe"),
                local.join("Claude/Claude.exe"),
            ]);
        }
        if let Some(application) = windows_manifest_application(CLAUDE_DESKTOP_QUERY) {
            let path = application.executable;
            paths.push(path);
        }
    }
    if let Some(path) = resolve_executable(
        None,
        if cfg!(windows) {
            &["Claude.exe", "claude-desktop.exe"]
        } else {
            &["claude-desktop"]
        },
    ) {
        paths.push(path);
    }
    let _ = home;
    Ok(paths)
}

#[cfg(windows)]
#[derive(serde::Deserialize)]
struct WindowsManifestApplication {
    executable: PathBuf,
    app_id: String,
}

#[cfg(windows)]
#[derive(Clone, Copy)]
enum WindowsPackageSelector {
    NameAndPublisher {
        name_pattern: &'static str,
        publisher_pattern: &'static str,
    },
    FamilyName(&'static str),
}

#[cfg(windows)]
#[derive(Clone, Copy)]
struct WindowsManifestQuery {
    package: WindowsPackageSelector,
    application_id_pattern: &'static str,
    executable_pattern: &'static str,
}

#[cfg(windows)]
const CHATGPT_DESKTOP_QUERY: WindowsManifestQuery = WindowsManifestQuery {
    package: WindowsPackageSelector::NameAndPublisher {
        name_pattern: "ChatGPT",
        publisher_pattern: "OpenAI",
    },
    application_id_pattern: ".*",
    executable_pattern: r"^ChatGPT\.exe$",
};

#[cfg(windows)]
const CHATGPT_STORE_QUERY: WindowsManifestQuery = WindowsManifestQuery {
    package: WindowsPackageSelector::FamilyName("OpenAI.Codex_2p2nqsd0c76g0"),
    application_id_pattern: r"^App$",
    executable_pattern: r"^.+\.exe$",
};

#[cfg(windows)]
const CLAUDE_DESKTOP_QUERY: WindowsManifestQuery = WindowsManifestQuery {
    package: WindowsPackageSelector::NameAndPublisher {
        name_pattern: "^Claude$",
        publisher_pattern: "Anthropic",
    },
    application_id_pattern: ".*",
    executable_pattern: r"^Claude\.exe$",
};

#[cfg(windows)]
fn windows_chatgpt_application() -> Option<WindowsManifestApplication> {
    windows_manifest_application(CHATGPT_STORE_QUERY)
        .or_else(|| windows_manifest_application(CHATGPT_DESKTOP_QUERY))
}

#[cfg(windows)]
fn windows_manifest_application(query: WindowsManifestQuery) -> Option<WindowsManifestApplication> {
    let package_filter = match query.package {
        WindowsPackageSelector::NameAndPublisher {
            name_pattern,
            publisher_pattern,
        } => format!(
            "$_.Name -match '{name_pattern}' -and $_.Publisher -match '{publisher_pattern}'"
        ),
        WindowsPackageSelector::FamilyName(package_family_name) => {
            format!("$_.PackageFamilyName -eq '{package_family_name}'")
        }
    };
    let script = format!(
        "$ErrorActionPreference = 'Stop'; [Console]::OutputEncoding = (New-Object -TypeName System.Text.UTF8Encoding -ArgumentList $false); try {{ $packages = @(Get-AppxPackage -ErrorAction Stop | Where-Object {{ {package_filter} }}); foreach ($package in $packages) {{ $manifestPath = Join-Path $package.InstallLocation 'AppxManifest.xml'; if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) {{ continue }}; [xml]$manifest = Get-Content -LiteralPath $manifestPath -Raw; foreach ($application in $manifest.Package.Applications.Application) {{ $relative = [string]$application.Executable; if ($relative -and $application.Id -match '{application_id_pattern}' -and [IO.Path]::GetFileName($relative) -match '{executable_pattern}') {{ $candidate = Join-Path $package.InstallLocation $relative; if (Test-Path -LiteralPath $candidate -PathType Leaf) {{ $result = [pscustomobject]@{{ executable = $candidate; app_id = ($package.PackageFamilyName + '!' + $application.Id) }}; [Console]::Out.Write(($result | ConvertTo-Json -Compress)); exit 0 }} }} }} }}; exit 1 }} catch {{ exit 2 }}",
        package_filter = package_filter,
        application_id_pattern = query.application_id_pattern,
        executable_pattern = query.executable_pattern
    );
    let mut command = Command::new("powershell.exe");
    credentials::suppress_console_window(&mut command);
    let output = command
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let application: WindowsManifestApplication = serde_json::from_slice(&output.stdout).ok()?;
    validate_executable(&application.executable).ok()?;
    Some(application)
}

#[cfg(windows)]
pub(super) fn desktop_app_id(target: Target) -> Option<String> {
    let application = match target {
        Target::Codex => windows_chatgpt_application(),
        Target::CodexCli => None,
        Target::ClaudeDesktop => windows_manifest_application(CLAUDE_DESKTOP_QUERY),
        Target::ClaudeCode => None,
    }?;
    Some(application.app_id)
}

fn resolve_executable(explicit: Option<&str>, names: &[&str]) -> Option<PathBuf> {
    if let Some(path) = explicit {
        let path = PathBuf::from(path);
        return validate_executable(&path).ok().map(|_| path);
    }
    let mut paths: Vec<PathBuf> = env::var_os("PATH")
        .map(|value| env::split_paths(&value).collect())
        .unwrap_or_default();
    #[cfg(windows)]
    paths.retain(|path| {
        !path
            .to_string_lossy()
            .to_ascii_lowercase()
            .replace('/', "\\")
            .ends_with("\\microsoft\\windowsapps")
    });
    if let Ok(home) = credentials::home_dir() {
        paths.push(home.join(".local/bin"));
    }
    paths
        .into_iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| validate_executable(path).is_ok())
}

fn validate_executable(path: &Path) -> Result<(), String> {
    if !path.is_absolute() || !path.is_file() {
        return Err("Исполняемый файл не найден. Укажите абсолютный путь к программе.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(path)
            .map_err(|_| "Не удалось прочитать файл приложения.".to_string())?
            .permissions()
            .mode()
            & 0o111
            == 0
        {
            return Err("У файла приложения нет права на запуск.".into());
        }
    }
    Ok(())
}

pub(super) fn check_helpers(target: Target) -> Result<(), String> {
    #[cfg(unix)]
    {
        if !Path::new("/bin/sh").is_file() || !Path::new("/bin/cat").is_file() {
            return Err("Не найдены /bin/sh или /bin/cat.".into());
        }
        if target == Target::ClaudeDesktop && resolve_executable(None, &["awk"]).is_none() {
            return Err("Не найдена системная программа awk.".into());
        }
    }
    #[cfg(windows)]
    {
        let root = PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()));
        let helper = match target {
            Target::Codex | Target::CodexCli | Target::ClaudeDesktop => {
                root.join("System32/WindowsPowerShell/v1.0/powershell.exe")
            }
            Target::ClaudeCode => root.join("System32/cmd.exe"),
        };
        if !helper.is_file() {
            return Err(format!(
                "Не найден системный компонент {}",
                helper.display()
            ));
        }
    }
    let _ = target;
    Ok(())
}
