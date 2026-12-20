//! 仅接受显式工作区内的普通文件。逐段检查，避免 canonicalize 先跟随链接。
use super::*;
use std::fs::{File, Metadata, OpenOptions};
use std::io::Read;
use std::path::Component;

pub(super) fn denied() -> Error {
    Error::new(
        "PERMISSION",
        "仅允许工作区内的普通文件和目录，禁止链接、云盘和特殊路径",
    )
}

pub(super) fn require_write(allowed: bool) -> Result<()> {
    if allowed {
        Ok(())
    } else {
        Err(Error::new("PERMISSION", "未授权写入工作区"))
    }
}

pub(super) fn valid_name(name: &str) -> Result<()> {
    let upper = name.to_ascii_uppercase();
    let base = upper.split('.').next().unwrap_or_default().trim_end();
    if name.is_empty()
        || name.ends_with([' ', '.'])
        || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
        || matches!(base, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (base.starts_with("COM") || base.starts_with("LPT"))
            && base[3..].chars().count() == 1
            && base.ends_with([
                '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³',
            ])
    {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn local_name(name: &str) -> Result<()> {
    valid_name(name)?;
    let upper = name.to_ascii_uppercase();
    if ["ONEDRIVE", "DROPBOX", "ICLOUD", "ONEDRI~", "DROPBO~"]
        .iter()
        .any(|s| upper.starts_with(s))
    {
        return Err(denied());
    }
    Ok(())
}

fn ordinary(meta: &Metadata) -> Result<()> {
    if meta.is_symlink() || !(meta.is_dir() || meta.is_file()) {
        return Err(denied());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // 重解析点、Offline、RecallOnOpen、RecallOnDataAccess。
        if meta.file_attributes() & 0x441400 != 0 {
            return Err(denied());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.is_file() && meta.nlink() != 1 {
            return Err(denied());
        }
    }
    Ok(())
}

#[cfg(windows)]
fn handle_info(
    file: &File,
) -> Result<windows_sys::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file 在调用期间存活，info 是可写的输出结构。
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(ioerr(std::io::Error::last_os_error()));
    }
    Ok(info)
}

pub(super) fn identity(path: &Path, meta: &Metadata) -> Result<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES;
        let _ = meta;
        let file = open_options()
            .access_mode(FILE_READ_ATTRIBUTES)
            .open(path)
            .map_err(ioerr)?;
        let info = handle_info(&file)?;
        Ok((u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = path;
        Ok(meta.ino())
    }
    #[cfg(not(any(windows, unix)))]
    {
        Ok(0)
    }
}

#[cfg(windows)]
fn open_options() -> OpenOptions {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::*;
    let mut options = OpenOptions::new();
    options
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    options
}

pub(super) fn open_file(path: &Path, append: bool) -> Result<File> {
    check_io()?;
    #[cfg(windows)]
    let mut options = open_options();
    #[cfg(not(windows))]
    let mut options = OpenOptions::new();
    let f = options
        .read(!append)
        .append(append)
        .open(path)
        .map_err(ioerr)?;
    let m = f.metadata().map_err(ioerr)?;
    ordinary(&m)?;
    if !m.is_file() {
        return Err(denied());
    }
    #[cfg(windows)]
    if handle_info(&f)?.nNumberOfLinks != 1 {
        return Err(denied());
    }
    Ok(f)
}

pub(super) fn inspect(path: &Path) -> Result<Option<Metadata>> {
    check_io()?;
    let meta = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(ioerr(e)),
    };
    ordinary(&meta)?;
    #[cfg(windows)]
    if meta.is_file() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES;
        let file = open_options()
            .access_mode(FILE_READ_ATTRIBUTES)
            .open(path)
            .map_err(ioerr)?;
        if handle_info(&file)?.nNumberOfLinks != 1 {
            return Err(denied());
        }
    }
    check_io()?;
    Ok(Some(meta))
}

pub(super) struct Workspace {
    pub root: PathBuf,
    // Windows 保持父目录句柄且不共享 DELETE，直至本次步骤完成。
    #[cfg(windows)]
    guards: std::cell::RefCell<std::collections::HashMap<PathBuf, File>>,
}

impl Workspace {
    pub fn new(root: &Path) -> Result<Self> {
        if root.as_os_str().is_empty() {
            return Err(denied());
        }
        let root = std::path::absolute(root).map_err(ioerr)?;
        let ws = Self {
            root,
            #[cfg(windows)]
            guards: Default::default(),
        };
        let mut path = PathBuf::new();
        for component in ws.root.components() {
            match component {
                Component::Normal(name) => {
                    local_name(name.to_str().ok_or_else(denied)?)?;
                    path.push(name);
                    ws.guard(&path)?;
                }
                Component::Prefix(prefix)
                    if matches!(
                        prefix.kind(),
                        std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
                    ) =>
                {
                    path.push(prefix.as_os_str())
                }
                Component::RootDir => path.push(component.as_os_str()),
                _ => return Err(denied()),
            }
        }
        ws.guard(&ws.root)?;
        Ok(ws)
    }

    pub fn guard(&self, path: &Path) -> Result<()> {
        check_io()?;
        #[cfg(windows)]
        if self.guards.borrow().contains_key(path) {
            return Ok(());
        }
        if !inspect(path)?.is_some_and(|m| m.is_dir()) {
            return Err(denied());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES;
            let dir = open_options()
                .access_mode(FILE_READ_ATTRIBUTES)
                .open(path)
                .map_err(ioerr)?;
            let meta = dir.metadata().map_err(ioerr)?;
            ordinary(&meta)?;
            if !meta.is_dir() {
                return Err(denied());
            }
            self.guards.borrow_mut().insert(path.to_owned(), dir);
        }
        Ok(())
    }

    pub fn resolve(&self, raw: &str) -> Result<PathBuf> {
        if raw.trim().is_empty() {
            return Err(Error::step("路径不能为空"));
        }
        let p = Path::new(raw);
        let rel = if p.is_absolute() {
            p.strip_prefix(&self.root).map_err(|_| denied())?
        } else {
            p
        };
        let mut path = self.root.clone();
        let mut parts = rel.components().peekable();
        while let Some(part) = parts.next() {
            if part == Component::CurDir {
                continue;
            }
            let Component::Normal(name) = part else {
                return Err(denied());
            };
            local_name(name.to_str().ok_or_else(denied)?)?;
            path.push(name);
            if let Some(meta) = inspect(&path)?
                && parts.peek().is_some()
                && meta.is_dir()
            {
                self.guard(&path)?;
            }
        }
        Ok(path)
    }

    pub fn mkdir(&self, path: &Path) -> Result<()> {
        let mut dir = self.root.clone();
        for part in path.strip_prefix(&dir).map_err(|_| denied())?.components() {
            let Component::Normal(name) = part else {
                return Err(denied());
            };
            local_name(name.to_str().ok_or_else(denied)?)?;
            dir.push(name);
            if inspect(&dir)?.is_none() {
                check_io()?;
                fs::create_dir(&dir).map_err(ioerr)?
            }
            self.guard(&dir)?;
        }
        Ok(())
    }
}

pub(super) fn new_file(path: &Path) -> Result<File> {
    check_io()?;
    File::create_new(path).map_err(ioerr)
}

// 下载及其他新文件先写入同目录临时文件。确认动作仍有效后再以禁止覆盖方式发布。
pub(super) fn write_checked(path: &Path, source: impl Read) -> Result<()> {
    check_io()?;
    if inspect(path)?.is_some() {
        return Err(Error::step("目标已存在，禁止覆盖"));
    }
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or_else(denied)?).map_err(ioerr)?;
    copy_checked(source, &mut temp)?;
    check_io()?;
    temp.persist_noclobber(path).map_err(ioerr)?;
    Ok(())
}

pub fn metadata(root: &Path, path: &str) -> Result<Metadata> {
    let ws = Workspace::new(root)?;
    inspect(&ws.resolve(path)?)?.ok_or_else(|| Error::step("路径不存在"))
}

pub fn read_bytes(root: &Path, path: &str, limit: u64) -> Result<Vec<u8>> {
    let ws = Workspace::new(root)?;
    let path = ws.resolve(path)?;
    let file = open_file(&path, false)?;
    if file.metadata().map_err(ioerr)?.len() > limit {
        return Err(limit_err());
    }
    let mut bytes = vec![];
    copy_checked(file.take(limit.saturating_add(1)), &mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(limit_err());
    }
    Ok(bytes)
}

pub fn write_new(root: &Path, writable: bool, path: &str, bytes: &[u8]) -> Result<PathBuf> {
    require_write(writable)?;
    let ws = Workspace::new(root)?;
    let path = ws.resolve(path)?;
    write_checked(&path, bytes)?;
    Ok(path)
}
