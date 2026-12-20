use super::Snapshot;
use std::{
    fs,
    io::{self, Write},
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
use zeroize::{Zeroize, Zeroizing};

const LIMIT: usize = 192 * 1024 * 1024;

// 仅当前 Windows 用户可解密，不设置 CRYPTPROTECT_LOCAL_MACHINE。
pub(crate) fn dpapi(input: &mut [u8], encrypt: bool) -> Result<Vec<u8>, String> {
    if input.is_empty() || input.len() > LIMIT {
        return Err("加密数据大小异常".into());
    }
    let src = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_mut_ptr(),
    };
    let mut dst = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &src,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        } else {
            CryptUnprotectData(
                &src,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        };
        if ok == 0 {
            return Err("无法处理加密数据，请在原 Windows 账号中重试".into());
        }
        if dst.pbData.is_null() {
            return Err("Windows 返回空数据".into());
        }
        let data = std::slice::from_raw_parts_mut(dst.pbData, dst.cbData as usize);
        let bytes = data.to_vec();
        data.zeroize();
        LocalFree(dst.pbData.cast());
        Ok(bytes)
    }
}

pub fn load(path: &Path) -> Result<Option<Snapshot>, String> {
    match fs::metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Ok(m) if m.len() <= LIMIT as u64 => {}
        _ => return Err("无法读取 Next 缓存".into()),
    }
    let mut bytes = fs::read(path).map_err(|e| e.to_string())?;
    let clear = Zeroizing::new(dpapi(&mut bytes, false)?);
    serde_json::from_slice(&clear)
        .map(Some)
        .map_err(|_| "Next 缓存异常，请重新拉取".into())
}

pub(super) fn save(path: &Path, data: &Snapshot) -> Result<(), String> {
    let mut json = Zeroizing::new(serde_json::to_vec(data).map_err(|e| e.to_string())?);
    let encrypted = dpapi(&mut json, true)?;
    if encrypted.len() > LIMIT {
        return Err("Next 缓存过大".into());
    }
    let write = || -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        file.write_all(&encrypted)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    };
    write().map_err(|e| format!("保存 Next 缓存失败 · {e}"))
}

pub fn clear(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
