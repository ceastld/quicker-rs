use super::*;
use operations::walk;
use std::{collections::HashSet, io::Read};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

fn pack(ws: &Workspace, p: &Params) -> Result<PathBuf> {
    let source = p.s("sourcepath", "");
    let sources = source
        .lines()
        .filter(|s| !s.is_empty())
        .map(|s| ws.resolve(s))
        .collect::<Result<Vec<_>>>()?;
    let first = sources.first().ok_or_else(|| Error::step("缺少源路径"))?;
    let target = match p.s("targetzipfile", "").as_str() {
        "" => ws.root.join(format!("{:032x}.zip", rand::random::<u128>())),
        "." if first != &ws.root => {
            let name = first.file_name().ok_or_else(denied)?.to_string_lossy();
            first.with_file_name(format!("{name}.zip"))
        }
        s => ws.resolve(s)?,
    };
    if inspect(&target)?.is_some() {
        return Err(Error::step("禁止覆盖已有压缩包"));
    }
    let level = p.i("level", 1)?;
    if !(0..=9).contains(&level) {
        return Err(Error::step("压缩级别应为 0-9"));
    }
    let comment = p.s("comment", "");
    if comment.len() > u16::MAX as usize {
        return Err(limit_err());
    }
    let options = if level == 0 {
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
    } else {
        SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(level))
    };
    let mut entries = vec![];
    let mut names = HashSet::new();
    let mut bytes = 0u64;
    let keep = sources.len() > 1 || p.b("keepbasefolder", false)?;
    for path in sources {
        let meta = inspect(&path)?.ok_or_else(|| Error::step("源路径不存在"))?;
        let dir = meta.is_dir();
        let base = if dir && !keep {
            &path
        } else {
            path.parent().ok_or_else(denied)?
        };
        let mut add = |file: PathBuf, meta: fs::Metadata| -> Result<()> {
            let name = file
                .strip_prefix(base)
                .map_err(|_| denied())?
                .to_str()
                .ok_or_else(denied)?
                .replace('\\', "/");
            if !names.insert(name.to_lowercase()) {
                return Err(Error::step("压缩包中路径重复"));
            }
            if meta.is_file() {
                bytes = bytes.checked_add(meta.len()).ok_or_else(limit_err)?
            }
            if entries.len() >= MAX_ENTRIES || bytes > MAX_BYTES {
                return Err(limit_err());
            }
            entries.push((file, name, meta));
            Ok(())
        };
        if !dir || keep {
            add(path.clone(), meta)?
        }
        if dir {
            for (item, m) in walk(ws, &path, true, true, None)? {
                add(item, m)?
            }
        }
    }
    check_io()?;
    let mut temp =
        tempfile::NamedTempFile::new_in(target.parent().ok_or_else(denied)?).map_err(ioerr)?;
    let mut writer = ZipWriter::new(temp.as_file_mut());
    writer.set_comment(comment);
    for (path, name, meta) in entries {
        check_io()?;
        if meta.is_dir() {
            writer.add_directory(name, options).map_err(ioerr)?;
        } else {
            writer.start_file(name, options).map_err(ioerr)?;
            let mut file = open_file(&path, false)?.take(meta.len() + 1);
            if copy_checked(&mut file, &mut writer)? != meta.len() {
                return Err(Error::step("压缩期间文件大小发生变化"));
            }
        }
    }
    check_io()?;
    writer.finish().map_err(ioerr)?;
    check_io()?;
    temp.persist_noclobber(&target).map_err(ioerr)?;
    Ok(target)
}

fn unpack(ws: &Workspace, p: &Params) -> Result<PathBuf> {
    let source = ws.resolve(&p.s("sourcezipfile", ""))?;
    let dest = match p.s("outputpath", "").as_str() {
        "." => source.parent().ok_or_else(denied)?.to_owned(),
        "*" | "" => {
            let name = source.file_stem().ok_or_else(denied)?;
            local_name(name.to_str().ok_or_else(denied)?)?;
            source.with_file_name(name)
        }
        s => ws.resolve(s)?,
    };
    let file = open_file(&source, false)?;
    if file.metadata().map_err(ioerr)?.len() > MAX_BYTES + 8 * 1024 * 1024 {
        return Err(limit_err());
    }
    let mut archive = ZipArchive::new(file).map_err(ioerr)?;
    if archive.len() > MAX_ENTRIES {
        return Err(limit_err());
    }
    let skip = p.b("skipoverwriteerror", false)?;
    let mut remaining = MAX_BYTES;
    let mut names = HashSet::new();
    let mut files = HashSet::new();
    let mut dirs = HashSet::new();
    let mut items = Vec::new();
    // 先验证全部条目及 CRC，再写入新文件。失败时不会因后面的恶意路径留下前面的文件。
    for i in 0..archive.len() {
        check_io()?;
        let entry = archive.by_index(i).map_err(ioerr)?;
        if entry.is_symlink() || entry.enclosed_name().is_none() {
            return Err(denied());
        }
        let dir = entry.is_dir();
        let raw = entry.name().replace('\\', "/");
        let raw = raw.strip_suffix('/').unwrap_or(&raw);
        let mut path = dest.clone();
        let mut parts = raw.split('/').peekable();
        while let Some(part) = parts.next() {
            local_name(part)?;
            path.push(part);
            if parts.peek().is_some() || dir {
                dirs.insert(path.to_string_lossy().to_lowercase());
            }
        }
        let path = ws.resolve(path.to_str().ok_or_else(denied)?)?;
        let key = path.to_string_lossy().to_lowercase();
        if !names.insert(key.clone()) {
            return Err(Error::step("压缩包中路径重复"));
        }
        if !dir {
            files.insert(key);
        }
        if let Some(existing) = inspect(&path)? {
            if dir && existing.is_dir() || !dir && existing.is_file() && skip {
                continue;
            }
            return Err(Error::step("解压路径已存在，禁止覆盖"));
        }
        let size = entry.size();
        remaining = remaining.checked_sub(size).ok_or_else(limit_err)?;
        let mut bytes = Vec::new();
        copy_checked(entry.take(size + 1), &mut bytes)?;
        if size != bytes.len() as u64 || dir && size != 0 {
            return Err(Error::step("ZIP 条目大小不符"));
        }
        items.push((path, dir, bytes));
    }
    if !files.is_disjoint(&dirs) {
        return Err(Error::step("压缩包中文件与目录路径冲突"));
    }
    ws.mkdir(&dest)?;
    for (path, dir, bytes) in items {
        if dir {
            ws.mkdir(&path)?;
        } else {
            ws.mkdir(path.parent().ok_or_else(denied)?)?;
            write_checked(&path, bytes.as_slice())?;
        }
    }
    Ok(dest)
}

pub(super) fn run(ws: &Workspace, p: &Params) -> Result<Values> {
    if !p.s("password", "").is_empty() {
        return Err(Error::step("暂不支持加密压缩包"));
    }
    let path = match p.s("type", "Zip").to_ascii_lowercase().as_str() {
        "zip" => pack(ws, p)?,
        "unzip" => unpack(ws, p)?,
        _ => return Err(Error::step("未知 ZIP 操作")),
    };
    Ok(object(json!({"resultPath":path})))
}
