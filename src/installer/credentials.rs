#[cfg(unix)]
use std::fs::Permissions;
#[cfg(any(target_os = "macos", windows))]
use std::process::Stdio;
use std::{
    env, fs,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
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

pub fn suppress_console_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    #[cfg(not(windows))]
    let _ = command;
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

pub fn refuse_symlinks_within(root: &Path, path: &Path) -> Result<(), String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| "путь выходит за пределы настроек приложения".to_string())?;
    let mut current = root.to_path_buf();
    refuse_symlink(&current)?;
    for component in relative.components() {
        match component {
            std::path::Component::Normal(part) => current.push(part),
            _ => return Err("путь файла конфигурации должен быть безопасным".into()),
        }
        refuse_symlink(&current)?;
    }
    Ok(())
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
        let mut command = Command::new("whoami.exe");
        suppress_console_window(&mut command);
        let who = command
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
        let mut command = Command::new(icacls);
        suppress_console_window(&mut command);
        let status = command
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

const MAX_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;
const MAX_BACKUP_FILE_BYTES: u64 = 80 * 1024 * 1024;

#[derive(serde::Serialize, serde::Deserialize)]
struct BackupArchive {
    version: u8,
    entries: Vec<BackupEntry>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct BackupEntry {
    path: PathBuf,
    data: Option<Vec<u8>>,
    #[serde(default)]
    mode: Option<u32>,
}

pub fn backup_files(
    credentials: &Credentials,
    target: &str,
    paths: &[PathBuf],
) -> Result<(), String> {
    validate_backup_name(target)?;
    if paths.is_empty() || paths.len() > 256 {
        return Err("не удалось определить файлы для резервной копии".into());
    }

    let mut entries = Vec::with_capacity(paths.len());
    let mut seen = std::collections::HashSet::new();
    let mut total_bytes = 0usize;
    for path in paths {
        validate_snapshot_path(path)?;
        if !seen.insert(path.clone()) {
            continue;
        }
        let entry = read_backup_entry(path)?;
        total_bytes = total_bytes.saturating_add(entry.data.as_ref().map_or(0, Vec::len));
        if total_bytes > MAX_SNAPSHOT_BYTES {
            return Err("конфигурация слишком велика для резервной копии".into());
        }
        entries.push(entry);
    }

    let archive = BackupArchive {
        version: 1,
        entries,
    };
    let encoded = serde_json::to_vec(&archive)
        .map_err(|_| "не удалось подготовить резервную копию".to_string())?;
    if encoded.len() as u64 > MAX_BACKUP_FILE_BYTES {
        return Err("резервная копия слишком велика".into());
    }
    let directory = credentials.root.join("backups");
    ensure_directory(&directory, true)?;
    write_private(&directory.join(format!("{target}.json")), &encoded)
}

pub fn restore_files(
    credentials: &Credentials,
    target: &str,
    target_label: &str,
    allowed_roots: &[PathBuf],
) -> Result<(), String> {
    let entries = load_backup(credentials, target, target_label, allowed_roots)?;
    apply_file_states(entries)
}

fn load_backup(
    credentials: &Credentials,
    target: &str,
    target_label: &str,
    allowed_roots: &[PathBuf],
) -> Result<Vec<BackupEntry>, String> {
    validate_backup_name(target)?;
    let path = credentials
        .root
        .join("backups")
        .join(format!("{target}.json"));
    refuse_symlink(&path)?;
    let metadata = fs::metadata(&path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            format!("резервная копия {target_label} не найдена")
        } else {
            "не удалось прочитать резервную копию".to_string()
        }
    })?;
    if !metadata.is_file() || metadata.len() > MAX_BACKUP_FILE_BYTES {
        return Err("файл резервной копии имеет неподдерживаемый тип или слишком велик".into());
    }
    let encoded = fs::read(path).map_err(|_| "не удалось прочитать резервную копию".to_string())?;
    let archive: BackupArchive = serde_json::from_slice(&encoded)
        .map_err(|_| "резервная копия повреждена или имеет неизвестный формат".to_string())?;
    if archive.version != 1 || archive.entries.is_empty() || archive.entries.len() > 256 {
        return Err("резервная копия повреждена или имеет неизвестный формат".into());
    }

    let mut total_bytes = 0usize;
    let mut seen = std::collections::HashSet::new();
    for entry in &archive.entries {
        validate_snapshot_path(&entry.path)?;
        if !seen.insert(&entry.path) {
            return Err("резервная копия содержит повторяющиеся пути".into());
        }
        let root = allowed_roots
            .iter()
            .find(|root| entry.path.starts_with(root) && entry.path.as_path() != root.as_path())
            .ok_or_else(|| {
                "путь резервной копии выходит за пределы настроек выбранного приложения".to_string()
            })?;
        refuse_symlinks_within(root, &entry.path)?;
        total_bytes = total_bytes.saturating_add(entry.data.as_ref().map_or(0, Vec::len));
        if total_bytes > MAX_SNAPSHOT_BYTES {
            return Err("резервная копия слишком велика".into());
        }
        if entry.mode.is_some_and(|mode| mode & !0o7777 != 0) {
            return Err("резервная копия содержит неподдерживаемые права доступа".into());
        }
    }
    Ok(archive.entries)
}

pub fn inspect_backup(
    credentials: &Credentials,
    target: &str,
    target_label: &str,
    allowed_roots: &[PathBuf],
) -> Result<(), String> {
    let entries = load_backup(credentials, target, target_label, allowed_roots)?;
    for entry in entries {
        read_backup_entry(&entry.path)?;
    }
    Ok(())
}

pub fn with_rollback<T>(
    credentials: &Credentials,
    paths: &[PathBuf],
    allowed_roots: &[PathBuf],
    operation: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    for path in paths {
        let root = allowed_roots
            .iter()
            .find(|root| path.starts_with(root) && path.as_path() != root.as_path())
            .ok_or_else(|| {
                "путь файла конфигурации выходит за пределы настроек приложения".to_string()
            })?;
        refuse_symlinks_within(root, path)?;
    }
    let suffix: String = Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .map(|value| {
            if value.is_ascii_digit() {
                (b'g' + (value as u8 - b'0')) as char
            } else {
                value
            }
        })
        .collect();
    let name = format!("attempt-{suffix}");
    backup_files(credentials, &name, paths)?;
    let archive = credentials
        .root
        .join("backups")
        .join(format!("{name}.json"));
    match operation() {
        Ok(value) => {
            fs::remove_file(&archive).map_err(|_| {
                format!(
                    "Настройка выполнена, но не удалось удалить временную копию {}",
                    archive.display()
                )
            })?;
            Ok(value)
        }
        Err(error) => match restore_files(credentials, &name, "текущей попытки", allowed_roots)
        {
            Ok(()) => {
                if fs::remove_file(&archive).is_err() {
                    return Err(format!(
                        "{error}; настройки восстановлены, временная копия сохранена в {}",
                        archive.display()
                    ));
                }
                Err(format!("{error}; настройки до этой попытки восстановлены"))
            }
            Err(_) => Err(format!(
                "{error}; не удалось полностью вернуть настройки. Временная копия сохранена в {}",
                archive.display()
            )),
        },
    }
}

fn validate_backup_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
    {
        return Err("недопустимое имя резервной копии".into());
    }
    Ok(())
}

fn validate_snapshot_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::CurDir
            )
        })
    {
        return Err("путь файла конфигурации должен быть абсолютным и безопасным".into());
    }
    Ok(())
}

fn read_backup_entry(path: &Path) -> Result<BackupEntry, String> {
    refuse_symlink(path)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.is_file() || metadata.len() > MAX_SNAPSHOT_BYTES as u64 {
                return Err(
                    "файл конфигурации имеет неподдерживаемый тип или слишком велик".into(),
                );
            }
            let data =
                fs::read(path).map_err(|_| "не удалось прочитать файл конфигурации".to_string())?;
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                Some(metadata.permissions().mode() & 0o7777)
            };
            #[cfg(not(unix))]
            let mode = None;
            Ok(BackupEntry {
                path: path.to_path_buf(),
                data: Some(data),
                mode,
            })
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BackupEntry {
            path: path.to_path_buf(),
            data: None,
            mode: None,
        }),
        Err(_) => Err("не удалось проверить файл конфигурации".into()),
    }
}

fn apply_file_states(states: Vec<BackupEntry>) -> Result<(), String> {
    struct Prepared {
        state: BackupEntry,
        previous: BackupEntry,
        temporary: Option<PathBuf>,
    }

    let mut prepared: Vec<Prepared> = Vec::with_capacity(states.len());
    let mut seen = std::collections::HashSet::new();
    for state in states {
        validate_snapshot_path(&state.path)?;
        if !seen.insert(state.path.clone()) {
            return Err("резервная копия содержит повторяющиеся пути".into());
        }
        refuse_symlink(&state.path)?;
        let previous = read_backup_entry(&state.path)?;
        prepared.push(Prepared {
            state,
            previous,
            temporary: None,
        });
    }

    for index in 0..prepared.len() {
        let Some(data) = prepared[index].state.data.as_deref() else {
            continue;
        };
        let parent = prepared[index]
            .state
            .path
            .parent()
            .ok_or_else(|| "не удалось определить каталог файла конфигурации".to_string())?;
        let temporary = prepared[index].state.path.with_file_name(format!(
            ".yarpneuro-restore-{}.tmp",
            Uuid::new_v4().simple()
        ));
        let staged =
            ensure_directory(parent, false).and_then(|()| write_new_private(&temporary, data));
        if let Err(error) = staged {
            for item in &prepared {
                if let Some(path) = &item.temporary {
                    let _ = fs::remove_file(path);
                }
            }
            return Err(error);
        }
        prepared[index].temporary = Some(temporary);
    }

    for index in 0..prepared.len() {
        let item = &prepared[index];
        let result = match (&item.state.data, &item.temporary) {
            (Some(_), Some(temporary)) => replace_file(temporary, &item.state.path),
            (None, None) => match fs::remove_file(&item.state.path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(_) => Err("не удалось удалить файл, созданный установщиком".into()),
            },
            _ => Err("резервная копия повреждена".into()),
        };
        let result = result.and_then(|()| set_saved_mode(&item.state));
        if let Err(error) = result {
            let mut restored = true;
            for changed in prepared[..=index].iter().rev() {
                restored &= apply_saved_state(&changed.previous).is_ok();
            }
            for leftover in &prepared[index..] {
                if let Some(path) = &leftover.temporary {
                    let _ = fs::remove_file(path);
                }
            }
            return Err(if restored {
                format!("{error}; прежние настройки восстановлены")
            } else {
                "не удалось восстановить конфигурацию и вернуть часть прежних настроек".into()
            });
        }
    }
    Ok(())
}

fn apply_saved_state(state: &BackupEntry) -> Result<(), String> {
    match &state.data {
        Some(data) => {
            write_private(&state.path, data)?;
            set_saved_mode(state)
        }
        None => match fs::remove_file(&state.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("не удалось удалить файл".into()),
        },
    }
}

fn set_saved_mode(state: &BackupEntry) -> Result<(), String> {
    #[cfg(unix)]
    if let Some(mode) = state.mode {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&state.path, fs::Permissions::from_mode(mode))
            .map_err(|_| "не удалось восстановить права доступа к файлу".to_string())?;
    }
    #[cfg(not(unix))]
    let _ = state;
    Ok(())
}

#[cfg(test)]
mod backup_tests {
    use super::*;

    fn test_root() -> PathBuf {
        let path = env::temp_dir().join(format!("yarpneuro-backup-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn restore_recreates_files_and_removes_paths_that_were_absent() {
        let root = test_root();
        let app_dir = root.join("app");
        let private_dir = root.join("private");
        fs::create_dir_all(&app_dir).unwrap();
        fs::create_dir_all(&private_dir).unwrap();
        let config = app_dir.join("settings.json");
        let generated = app_dir.join("generated.json");
        fs::write(&config, b"original").unwrap();
        let credentials = Credentials { root: private_dir };

        backup_files(&credentials, "unit", &[config.clone(), generated.clone()]).unwrap();
        fs::write(&config, b"yarpneuro").unwrap();
        fs::write(&generated, b"created during setup").unwrap();

        restore_files(&credentials, "unit", "test target", &[app_dir.clone()]).unwrap();

        assert_eq!(fs::read(&config).unwrap(), b"original");
        assert!(!generated.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restore_fails_when_backup_is_missing() {
        let root = test_root();
        let credentials = Credentials {
            root: root.join("private"),
        };
        fs::create_dir_all(&credentials.root).unwrap();

        let error =
            restore_files(&credentials, "unit", "test target", &[root.clone()]).unwrap_err();

        assert!(error.contains("резервная копия"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restore_rejects_paths_outside_the_selected_target() {
        let root = test_root();
        let private_dir = root.join("private");
        let app_dir = root.join("app");
        let outside = root.join("outside.json");
        fs::create_dir_all(&private_dir).unwrap();
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(&outside, b"keep me").unwrap();
        let credentials = Credentials { root: private_dir };
        backup_files(&credentials, "unit", &[outside.clone()]).unwrap();

        let error = restore_files(&credentials, "unit", "test target", &[app_dir]).unwrap_err();

        assert!(error.contains("путь резервной копии"));
        assert_eq!(fs::read(&outside).unwrap(), b"keep me");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn restore_rejects_a_symlinked_directory_inside_the_target() {
        use std::os::unix::fs::symlink;
        let root = test_root();
        let app = root.join("app");
        let outside = root.join("outside");
        let private = root.join("private");
        fs::create_dir_all(&app).unwrap();
        fs::create_dir_all(outside.join("sub")).unwrap();
        fs::create_dir_all(&private).unwrap();
        let target = outside.join("sub/settings.json");
        fs::write(&target, b"original").unwrap();
        symlink(&outside, app.join("linked")).unwrap();
        let credentials = Credentials { root: private };
        backup_files(
            &credentials,
            "unit",
            &[app.join("linked/sub/settings.json")],
        )
        .unwrap();
        fs::write(&target, b"current").unwrap();

        let inspection = inspect_backup(&credentials, "unit", "test", std::slice::from_ref(&app));
        let result = restore_files(&credentials, "unit", "test", &[app]);

        assert!(inspection.is_err());
        assert!(result.is_err());
        assert_eq!(fs::read(&target).unwrap(), b"current");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn inspection_rejects_missing_backup_without_creating_directories() {
        let root = test_root();
        let credentials = Credentials {
            root: root.join("private"),
        };

        let result = inspect_backup(
            &credentials,
            "unit",
            "test target",
            std::slice::from_ref(&root),
        );

        assert!(result.is_err());
        assert!(!credentials.root.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn inspection_rejects_backup_for_a_different_profile_without_restoring_it() {
        let root = test_root();
        let private = root.join("private");
        let outside = root.join("outside.json");
        let app = root.join("app");
        fs::create_dir_all(&private).unwrap();
        fs::create_dir_all(&app).unwrap();
        fs::write(&outside, b"before").unwrap();
        let credentials = Credentials { root: private };
        backup_files(&credentials, "unit", std::slice::from_ref(&outside)).unwrap();
        fs::write(&outside, b"after").unwrap();

        let result = inspect_backup(&credentials, "unit", "test target", &[app]);

        assert!(result.is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"after");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_installation_restores_the_state_before_the_attempt() {
        let root = test_root();
        let app = root.join("app");
        let private = root.join("private");
        fs::create_dir_all(&app).unwrap();
        fs::create_dir_all(&private).unwrap();
        let config = app.join("settings.json");
        let created = app.join("generated.json");
        fs::write(&config, b"before attempt").unwrap();
        let credentials = Credentials {
            root: private.clone(),
        };

        let result: Result<(), String> = with_rollback(
            &credentials,
            &[config.clone(), created.clone()],
            &[app, private],
            || {
                fs::write(&config, b"partially modified").unwrap();
                fs::write(&created, b"new file").unwrap();
                Err("installation failed".into())
            },
        );

        assert!(result.is_err());
        assert_eq!(fs::read(&config).unwrap(), b"before attempt");
        assert!(!created.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_attempt_keeps_the_original_restore_backup() {
        let root = test_root();
        let app = root.join("app");
        let private = root.join("private");
        fs::create_dir_all(&app).unwrap();
        fs::create_dir_all(&private).unwrap();
        let config = app.join("settings.json");
        fs::write(&config, b"original provider").unwrap();
        let credentials = Credentials {
            root: private.clone(),
        };
        backup_files(&credentials, "unit", std::slice::from_ref(&config)).unwrap();
        fs::write(&config, b"current provider").unwrap();

        let result: Result<(), String> = with_rollback(
            &credentials,
            std::slice::from_ref(&config),
            &[app.clone(), private],
            || {
                fs::write(&config, b"failed update").unwrap();
                Err("failed".into())
            },
        );

        assert!(result.is_err());
        assert_eq!(fs::read(&config).unwrap(), b"current provider");
        restore_files(&credentials, "unit", "test", &[app]).unwrap();
        assert_eq!(fs::read(&config).unwrap(), b"original provider");
        fs::remove_dir_all(root).unwrap();
    }
}
