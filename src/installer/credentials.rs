#[cfg(unix)]
use std::fs::Permissions;
#[cfg(any(target_os = "macos", windows))]
use std::process::{Command, Stdio};
use std::{
    env, fs,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

use uuid::Uuid;

#[derive(Clone, Copy)]
pub enum KeyKind {
    Codex,
    ClaudeDesktop,
    ClaudeCode,
}

impl KeyKind {
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Codex => "chatgpt-gateway-key",
            Self::ClaudeDesktop => "claude-gateway-key",
            Self::ClaudeCode => "claude-code-gateway-key",
        }
    }
}

pub struct Credentials {
    pub root: PathBuf,
}

impl Credentials {
    pub fn new() -> Result<Self, String> {
        let home = home_dir()?;
        let root = home.join(".yarpneuro-desktop");
        ensure_directory(&root, true)?;
        Ok(Self { root })
    }

    pub fn key_path(&self, kind: KeyKind) -> PathBuf {
        self.root.join(kind.file_name())
    }

    pub fn store(&self, kind: KeyKind, value: &str) -> Result<(), String> {
        if value.trim().is_empty() || value.trim() != value || value.chars().any(char::is_control) {
            return Err("ключ пустой или содержит лишние пробелы/переводы строк".into());
        }
        write_private(&self.key_path(kind), format!("{value}\n").as_bytes())
    }
}

pub fn home_dir() -> Result<PathBuf, String> {
    let value = if cfg!(target_os = "windows") {
        env::var_os("USERPROFILE").or_else(|| env::var_os("HOME"))
    } else {
        env::var_os("HOME")
    }
    .ok_or_else(|| "не удалось определить домашний каталог".to_string())?;
    let path = PathBuf::from(value);
    if !path.is_absolute() || path.parent().is_none() {
        return Err("домашний каталог должен быть абсолютным безопасным путём".into());
    }
    Ok(path)
}

pub fn ensure_directory(path: &Path, private: bool) -> Result<(), String> {
    refuse_symlink(path)?;
    fs::create_dir_all(path)
        .map_err(|_| format!("не удалось создать каталог {}", path.display()))?;
    refuse_symlink(path)?;
    if private {
        secure_path(path, true)?;
    }
    Ok(())
}

pub fn read_json_object(path: &Path) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    refuse_symlink(path)?;
    if !path.exists() {
        return Ok(serde_json::Map::new());
    }
    let metadata =
        fs::metadata(path).map_err(|_| "не удалось прочитать файл настроек".to_string())?;
    if !metadata.is_file() || metadata.len() > 16 * 1024 * 1024 {
        return Err("файл настроек имеет неподдерживаемый тип или слишком велик".into());
    }
    let data = fs::read(path).map_err(|_| "не удалось прочитать файл настроек".to_string())?;
    let value: serde_json::Value = serde_json::from_slice(&data)
        .map_err(|_| "файл настроек содержит некорректный JSON".to_string())?;
    value
        .as_object()
        .cloned()
        .ok_or_else(|| "корень файла настроек должен быть JSON-объектом".into())
}

pub fn write_private(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        ensure_directory(parent, false)?;
    }
    refuse_symlink(path)?;
    let temp = path.with_file_name(format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("config"),
        Uuid::new_v4().simple()
    ));
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temp)
            .map_err(|_| "не удалось подготовить временный файл настроек".to_string())?;
        secure_path(&temp, false)?;
        file.write_all(data)
            .map_err(|_| "не удалось записать файл настроек".to_string())?;
        file.sync_all()
            .map_err(|_| "не удалось синхронизировать файл настроек".to_string())?;
        drop(file);

        replace_file(&temp, path).map_err(|_| "не удалось сохранить файл настроек".to_string())?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub fn write_many_private(files: Vec<(PathBuf, Vec<u8>)>) -> Result<(), String> {
    struct Prepared {
        destination: PathBuf,
        temporary: PathBuf,
        previous: Option<Vec<u8>>,
    }

    let mut prepared: Vec<Prepared> = Vec::with_capacity(files.len());
    for (destination, data) in files {
        if let Some(parent) = destination.parent() {
            if let Err(error) = ensure_directory(parent, false) {
                for staged in &prepared {
                    let _ = fs::remove_file(&staged.temporary);
                }
                return Err(error);
            }
        }
        if let Err(error) = refuse_symlink(&destination) {
            for staged in &prepared {
                let _ = fs::remove_file(&staged.temporary);
            }
            return Err(error);
        }
        let previous = match fs::read(&destination) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => {
                for staged in &prepared {
                    let _ = fs::remove_file(&staged.temporary);
                }
                return Err("не удалось сохранить резервную копию".into());
            }
        };
        let temporary =
            destination.with_file_name(format!(".yarpneuro-{}.tmp", Uuid::new_v4().simple()));
        if let Err(error) = write_new_private(&temporary, &data) {
            for staged in &prepared {
                let _ = fs::remove_file(&staged.temporary);
            }
            return Err(error);
        }
        prepared.push(Prepared {
            destination,
            temporary,
            previous,
        });
    }

    let mut committed = 0usize;
    for item in &prepared {
        if let Err(_) = replace_file(&item.temporary, &item.destination) {
            let mut restored = true;
            for previous in prepared[..committed].iter().rev() {
                if let Some(bytes) = &previous.previous {
                    restored &= write_private(&previous.destination, bytes).is_ok();
                } else {
                    restored &= fs::remove_file(&previous.destination).is_ok();
                }
            }
            for leftover in &prepared[committed..] {
                let _ = fs::remove_file(&leftover.temporary);
            }
            return Err(if restored {
                "не удалось сохранить набор файлов; прежние настройки восстановлены".into()
            } else {
                "не удалось сохранить набор файлов и восстановить часть старых настроек; проверьте каталоги Claude Desktop и ~/.yarpneuro-desktop".into()
            });
        }
        committed += 1;
    }
    Ok(())
}

pub fn refuse_symlink(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(format!(
            "отказ: {} является символической ссылкой",
            path.display()
        )),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(format!("не удалось проверить путь {}", path.display())),
    }
}

fn write_new_private(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|_| "не удалось подготовить временный файл".to_string())?;
    let result = (|| {
        secure_path(path, false)?;
        file.write_all(data)
            .map_err(|_| "не удалось записать временный файл".to_string())?;
        file.sync_all()
            .map_err(|_| "не удалось синхронизировать временный файл".to_string())?;
        Ok(())
    })();
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

fn replace_file(from: &Path, to: &Path) -> Result<(), String> {
    refuse_symlink(to)?;
    #[cfg(unix)]
    {
        fs::rename(from, to).map_err(|_| "не удалось заменить файл".to_string())
    }
    #[cfg(windows)]
    {
        let backup =
            to.with_file_name(format!(".yarpneuro-backup-{}.tmp", Uuid::new_v4().simple()));
        let had_destination = to.exists();
        if had_destination {
            fs::rename(to, &backup)
                .map_err(|_| "не удалось подготовить замену файла".to_string())?;
        }
        match fs::rename(from, to) {
            Ok(()) => {
                if had_destination {
                    let _ = fs::remove_file(backup);
                }
                Ok(())
            }
            Err(_) => {
                if had_destination {
                    let _ = fs::rename(&backup, to);
                }
                Err("не удалось заменить файл".into())
            }
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        if to.exists() {
            fs::remove_file(to).map_err(|_| "не удалось заменить файл".to_string())?;
        }
        fs::rename(from, to).map_err(|_| "не удалось переименовать временный файл".to_string())
    }
}

fn secure_path(path: &Path, directory: bool) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if directory { 0o700 } else { 0o600 };
        fs::set_permissions(path, Permissions::from_mode(mode))
            .map_err(|_| "не удалось ограничить доступ к файлу".to_string())?;
        #[cfg(target_os = "macos")]
        {
            let status = Command::new("/bin/chmod")
                .arg("-N")
                .arg(path)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|_| "не удалось удалить ACL с закрытого файла".to_string())?;
            if !status.success() {
                return Err("не удалось удалить ACL с закрытого файла".into());
            }
            fs::set_permissions(path, Permissions::from_mode(mode))
                .map_err(|_| "не удалось ограничить доступ к файлу".to_string())?;
        }
    }
    #[cfg(windows)]
    {
        let who = Command::new("whoami.exe")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .map_err(|_| "не удалось определить текущего пользователя Windows".to_string())?;
        let user = String::from_utf8_lossy(&who.stdout).trim().to_string();
        if !who.status.success() || user.is_empty() {
            return Err("не удалось определить текущего пользователя Windows".into());
        }
        let permission = if directory { "(OI)(CI)F" } else { "F" };
        let grant = format!("{user}:{permission}");
        let system_root = env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let icacls = PathBuf::from(system_root)
            .join("System32")
            .join("icacls.exe");
        let status = Command::new(icacls)
            .arg(path)
            .args(["/inheritance:r", "/grant:r"])
            .arg(grant)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| "не удалось защитить файл ACL Windows".to_string())?;
        if !status.success() {
            return Err("не удалось защитить файл ACL Windows".into());
        }
    }
    #[cfg(not(any(unix, windows)))]
    let _ = (path, directory);
    Ok(())
}

pub fn write_helper(path: &Path, content: &str) -> Result<(), String> {
    write_private(path, content.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, Permissions::from_mode(0o700))
            .map_err(|_| "не удалось разрешить запуск помощника".to_string())?;
    }
    Ok(())
}

pub fn key_helper_paths(root: &Path, kind: KeyKind) -> Result<(PathBuf, PathBuf), String> {
    let key = root.join(kind.file_name());
    let extension = if cfg!(target_os = "windows") {
        "ps1"
    } else {
        "sh"
    };
    let helper = root.join(format!(
        "{}-key-helper.{extension}",
        kind.file_name().trim_end_matches("-gateway-key")
    ));
    Ok((key, helper))
}
