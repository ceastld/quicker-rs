use super::*;
use regex::Regex;
use sha2::Digest;
use std::{
    io::Read,
    time::{Duration, Instant},
};

pub(super) fn matcher(pattern: &str) -> Result<Regex> {
    if pattern.len() > 16_384 {
        return Err(limit_err());
    }
    let regex = if let Some(raw) = pattern.strip_prefix("regex:") {
        raw.to_owned()
    } else {
        let mut parts = vec![];
        for part in pattern.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            let mut expr = regex::escape(part).replace("\\*", ".*").replace("\\?", ".");
            if part.starts_with('.') && !part.contains('*') {
                expr.insert_str(0, ".*")
            }
            parts.push(expr);
        }
        if parts.is_empty() {
            parts.push(".*".into())
        }
        format!("(?i)^(?:{})$", parts.join("|"))
    };
    Regex::new(&regex).map_err(|e| Error::step(format!("文件筛选表达式无效 · {e}")))
}

pub(super) fn walk(
    ws: &Workspace,
    root: &Path,
    recursive: bool,
    strict: bool,
    timeout: Option<Duration>,
) -> Result<Vec<(PathBuf, fs::Metadata)>> {
    let start = Instant::now();
    let mut pending = vec![root.to_owned()];
    let mut entries = Vec::new();
    let mut count = 0;
    while let Some(dir) = pending.pop() {
        ws.guard(&dir)?;
        for entry in fs::read_dir(&dir).map_err(ioerr)? {
            check_io()?;
            count += 1;
            if count > MAX_ENTRIES {
                return Err(limit_err());
            }
            if timeout.is_some_and(|limit| start.elapsed() >= limit) {
                return Err(Error::new("TIMEOUT", "枚举目录超时"));
            }
            let entry = entry.map_err(ioerr)?;
            let path = entry.path();
            let check = entry
                .file_name()
                .to_str()
                .ok_or_else(denied)
                .and_then(local_name)
                .and_then(|_| inspect(&path));
            let meta = match check {
                Ok(Some(m)) => m,
                Ok(None) if !strict => continue,
                Ok(None) => return Err(Error::step("目录内容发生变动")),
                Err(e) if e.code == "PERMISSION" && !strict => continue,
                Err(e) => return Err(e),
            };
            if meta.is_dir() && recursive {
                pending.push(path.clone())
            }
            entries.push((path, meta));
        }
    }
    Ok(entries)
}

pub(super) fn info(ws: &Workspace, p: &Params) -> Result<Values> {
    let path = ws.resolve(&p.s("path", ""))?;
    let meta = inspect(&path)?;
    let m = meta.as_ref();
    let file = m.is_some_and(fs::Metadata::is_file);
    let dir = m.is_some_and(fs::Metadata::is_dir);
    #[cfg(windows)]
    let (hidden, system) = {
        use std::os::windows::fs::MetadataExt;
        let flags = m.map_or(0, fs::Metadata::file_attributes);
        (flags & 2 != 0, flags & 4 != 0)
    };
    #[cfg(not(windows))]
    let (hidden, system) = (
        path.file_name()
            .is_some_and(|s| s.to_string_lossy().starts_with('.')),
        false,
    );
    let time = |v: std::time::SystemTime| chrono::DateTime::<chrono::Utc>::from(v).to_rfc3339();
    let mut result = object(json!({
        "isExists":m.is_some(),"isFile":file,"isFolder":dir,
        "isReadonly":m.is_some_and(|x|x.permissions().readonly()),"isHidden":hidden,"isSystem":system,
        "fileLength":m.filter(|x|x.is_file()).map_or(0,fs::Metadata::len),"fileCount":0,"totalLength":0,
        "createTime":m.and_then(|x|x.created().ok()).map(time),"editTime":m.and_then(|x|x.modified().ok()).map(time),
        "md5hash":"","sha1hash":"","sha256hash":"","crc32hash":""
    }));
    let wants = |key: &str| {
        p.0.get("_outputs")
            .and_then(Value::as_array)
            .is_none_or(|keys| {
                keys.iter()
                    .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(key)))
            })
    };
    if dir && (wants("fileCount") || wants("totalLength")) {
        let mut count = 0;
        let mut size = 0u64;
        for (_, entry) in walk(ws, &path, true, false, None)? {
            if entry.is_file() {
                count += 1;
                size = size.checked_add(entry.len()).ok_or_else(limit_err)?;
            }
        }
        result.insert("fileCount".into(), count.into());
        result.insert("totalLength".into(), size.into());
    }
    if file
        && ["md5hash", "sha1hash", "sha256hash", "crc32hash"]
            .into_iter()
            .any(wants)
    {
        let mut input = open_file(&path, false)?;
        let mut md5 = wants("md5hash").then(md5::Md5::new);
        let mut sha1 = wants("sha1hash").then(sha1::Sha1::new);
        let mut sha256 = wants("sha256hash").then(sha2::Sha256::new);
        let mut crc = wants("crc32hash").then(crc32fast::Hasher::new);
        let mut buf = [0u8; 32768];
        loop {
            check_io()?;
            let n = input.read(&mut buf).map_err(ioerr)?;
            check_io()?;
            if n == 0 {
                break;
            }
            if let Some(hash) = &mut md5 {
                hash.update(&buf[..n]);
            }
            if let Some(hash) = &mut sha1 {
                hash.update(&buf[..n]);
            }
            if let Some(hash) = &mut sha256 {
                hash.update(&buf[..n]);
            }
            if let Some(hash) = &mut crc {
                hash.update(&buf[..n]);
            }
        }
        if let Some(hash) = md5 {
            result.insert("md5hash".into(), format!("{:x}", hash.finalize()).into());
        }
        if let Some(hash) = sha1 {
            result.insert("sha1hash".into(), format!("{:x}", hash.finalize()).into());
        }
        if let Some(hash) = sha256 {
            result.insert("sha256hash".into(), format!("{:x}", hash.finalize()).into());
        }
        if let Some(hash) = crc {
            result.insert(
                "crc32hash".into(),
                format!("{:08x}", hash.finalize()).into(),
            );
        }
    }
    Ok(result)
}

fn move_new(src: &Path, dst: &Path) -> Result<()> {
    check_io()?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::MoveFileW;
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let (from, to) = (wide(src), wide(dst));
        // SAFETY: 路径已排除内嵌 NUL，两个缓冲区以 NUL 结尾，调用期间保持存活。
        if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
            return Err(ioerr(io::Error::last_os_error()));
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, src, CWD, dst, RenameFlags::NOREPLACE).map_err(ioerr)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    Err(Error::step("当前平台不支持无覆盖移动"))
}

fn copy_file(src: &Path, dst: &Path) -> Result<()> {
    write_checked(dst, open_file(src, false)?)
}

fn transfer(ws: &Workspace, p: &Params, kind: &str, source: &Path) -> Result<PathBuf> {
    let info = inspect(source)?.ok_or_else(|| Error::step("源路径不存在"))?;
    if source == ws.root {
        return Err(denied());
    }
    let raw = p.s("dstpath", "");
    let mut dst = if kind == "rename" && Path::new(&raw).is_relative() {
        local_name(&raw)?;
        source.with_file_name(&raw)
    } else {
        ws.resolve(&raw)?
    };
    let into = kind.ends_with("Into")
        || kind.ends_with("File")
            && (raw.ends_with(['/', '\\']) || inspect(&dst)?.is_some_and(|m| m.is_dir()));
    if into {
        dst.push(source.file_name().ok_or_else(denied)?)
    }
    if dst.starts_with(source) || inspect(&dst)?.is_some() {
        return Err(Error::step("目标已存在或位于源路径内"));
    }
    if into {
        ws.mkdir(dst.parent().ok_or_else(denied)?)?
    }
    if kind.starts_with("copy") {
        if info.is_dir() {
            let entries = walk(ws, source, true, true, None)?;
            check_io()?;
            fs::create_dir(&dst).map_err(ioerr)?;
            ws.guard(&dst)?;
            for (entry, meta) in entries {
                check_io()?;
                let name = dst.join(entry.strip_prefix(source).map_err(|_| denied())?);
                if meta.is_dir() {
                    fs::create_dir(&name).map_err(ioerr)?;
                    ws.guard(&name)?;
                } else {
                    copy_file(&entry, &name)?
                }
            }
        } else {
            copy_file(source, &dst)?
        }
    } else {
        if info.is_dir() {
            // 扫描时使用独立工作区，移动前释放对子目录的句柄。
            let scan = Workspace::new(&ws.root)?;
            walk(&scan, source, true, true, None)?;
        }
        move_new(source, &dst)?;
    }
    Ok(dst)
}

pub(super) fn operation(ws: &Workspace, writable: bool, p: &Params) -> Result<Values> {
    let kind = p.s("type", "");
    let path = ws.resolve(&p.s("path", ""))?;
    if matches!(kind.as_str(), "enumFiles" | "enumDirs") {
        let re = matcher(&p.s("searchpattern", "*"))?;
        let seconds = p.i("timeoutseconds", 0)?;
        let timeout = (seconds > 0).then(|| Duration::from_secs(seconds as u64));
        let mut paths: Vec<_> = walk(ws, &path, p.b("isall", false)?, false, timeout)?
            .into_iter()
            .filter(|(path, m)| {
                m.is_dir() == (kind == "enumDirs")
                    && path
                        .file_name()
                        .is_some_and(|s| re.is_match(&s.to_string_lossy()))
            })
            .map(|(path, _)| path)
            .collect();
        paths.sort();
        return Ok(object(json!({"files":paths})));
    }
    require_write(writable)?;
    let result = match kind.as_str() {
        "makeDir" => {
            ws.mkdir(&path)?;
            path
        }
        "createFile" => {
            new_file(&path)?;
            path
        }
        "copyTo" | "copyFile" | "copyInto" | "moveFile" | "moveInto" | "rename" => {
            transfer(ws, p, &kind, &path)?
        }
        "deleteFile" | "deleteEmptyFolder" | "recycle" | "recycleNoUi" => {
            return Err(Error::new("PERMISSION", "工作区禁止删除"));
        }
        _ => return Err(Error::step(format!("不支持的文件操作 {kind}"))),
    };
    Ok(object(json!({"resultPath":result})))
}
