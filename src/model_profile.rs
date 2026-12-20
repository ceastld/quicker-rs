//! 模型设置与 Next 快照分开。密钥仅在保存和发请求时使用，永不作为动作变量传递。
use quicker_engine::{Error, Result, ai::AiConfig};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
use zeroize::{Zeroize, Zeroizing};

const FILE: &str = "model-v1.bin";
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    endpoint: String,
    model: String,
    key: String,
}
impl Drop for Settings {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}
/// 不向编辑器提供密文或明文。重新保存密钥也会改变此版本。
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Revision(Option<[u8; 32]>);
impl Revision {
    fn of(bytes: Option<&[u8]>) -> Self {
        Self(bytes.map(|blob| Sha256::digest(blob).into()))
    }
    pub fn exists(self) -> bool {
        self.0.is_some()
    }
}
#[derive(Default)]
pub struct Summary {
    pub endpoint: String,
    pub model: String,
    pub has_key: bool,
    pub revision: Revision,
    pub damaged: bool,
}
impl Summary {
    fn from_settings(entry: &Settings, revision: Revision) -> Self {
        Self {
            endpoint: entry.endpoint.clone(),
            model: entry.model.clone(),
            has_key: !entry.key.is_empty(),
            revision,
            damaged: false,
        }
    }
}
fn invalid() -> Error {
    Error::new(
        "MODEL_CONFIG",
        "无法读取本机模型配置，请检查配置目录后重新加载",
    )
}
fn conflict() -> Error {
    Error::new("MODEL_CONFLICT", "模型设置已被修改，请重新加载后再操作。")
}
fn sealed_bytes(dir: &Path) -> Result<Option<Vec<u8>>> {
    let p = dir.join(FILE);
    match fs::symlink_metadata(&p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Ok(m) if m.is_file() && m.len() <= 65536 && m.file_attributes() & 0x441400 == 0 => {}
        _ => return Err(invalid()),
    }
    fs::read(p).map(Some).map_err(|_| invalid())
}
fn decode(mut bytes: Vec<u8>) -> Result<Settings> {
    let plain =
        Zeroizing::new(crate::next::cache::dpapi(&mut bytes, false).map_err(|_| invalid())?);
    serde_json::from_slice(&plain).map_err(|_| invalid())
}
fn read(dir: &Path) -> Result<Option<Settings>> {
    sealed_bytes(dir)?.map(decode).transpose()
}
pub fn summary(dir: &Path) -> Result<Summary> {
    let Some(blob) = sealed_bytes(dir)? else {
        return Ok(Summary::default());
    };
    let revision = Revision::of(Some(&blob));
    Ok(match decode(blob) {
        Ok(entry) => Summary::from_settings(&entry, revision),
        // 无法解密时仍能安全地确认清除看到的这份配置，禁止直接覆盖。
        Err(_) => Summary {
            revision,
            damaged: true,
            ..Default::default()
        },
    })
}
fn unchanged(dir: &Path, expected: Revision) -> Result<Option<Vec<u8>>> {
    let blob = sealed_bytes(dir)?;
    if Revision::of(blob.as_deref()) != expected {
        return Err(conflict());
    }
    Ok(blob)
}
// 把校验、原子替换和删除串行化。独占文件随句柄关闭自动消失，进程异常退出也会释放。
fn lock(dir: &Path) -> Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(dir.join("model-v1.lock"))
        .map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                conflict()
            } else {
                Error::step("模型设置暂不可写，请检查目录权限或稍后重试")
            }
        })
}
pub fn save(
    dir: &Path,
    expected: Revision,
    endpoint: &str,
    model: &str,
    key: &str,
    reuse: bool,
) -> Result<Summary> {
    let _guard = lock(dir)?;
    let previous = unchanged(dir, expected)?.map(decode).transpose()?;
    let mut entry = Settings {
        endpoint: endpoint.trim().to_owned(),
        model: model.trim().to_owned(),
        key: key.to_owned(),
    };
    if reuse {
        let mut previous = previous.ok_or_else(invalid)?;
        if previous.endpoint != entry.endpoint || !entry.key.is_empty() {
            return Err(Error::step("更换接口后请重新填写密钥，或先清除旧设置"));
        }
        entry.key = std::mem::take(&mut previous.key);
    }
    if entry.endpoint.len() > 4096 || entry.endpoint.chars().any(char::is_control) {
        return Err(Error::step("模型接口地址无效"));
    }
    AiConfig::new(&entry.endpoint, &entry.model, &entry.key)?;
    let mut raw = Zeroizing::new(serde_json::to_vec(&entry).map_err(|_| invalid())?);
    let sealed = crate::next::cache::dpapi(&mut raw, true).map_err(|_| invalid())?;
    let write_error = || Error::step("无法写入模型配置，请检查目录权限");
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| write_error())?;
    tmp.write_all(&sealed)
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|_| write_error())?;
    unchanged(dir, expected)?;
    if expected.exists() {
        tmp.persist(dir.join(FILE)).map_err(|_| write_error())?;
    } else {
        tmp.persist_noclobber(dir.join(FILE)).map_err(|e| {
            if e.error.kind() == io::ErrorKind::AlreadyExists {
                conflict()
            } else {
                write_error()
            }
        })?;
    }
    Ok(Summary::from_settings(&entry, Revision::of(Some(&sealed))))
}

pub fn clear(dir: &Path, expected: Revision) -> Result<()> {
    let _guard = lock(dir)?;
    if unchanged(dir, expected)?.is_some() {
        fs::remove_file(dir.join(FILE)).map_err(|_| Error::step("清除本机模型配置失败"))?;
    }
    Ok(())
}
pub(crate) fn configured(dir: &Path) -> Result<AiConfig> {
    let s = read(dir)?.ok_or_else(|| {
        Error::new(
            "PERMISSION",
            "请先在动作管理页选择「模型设置」，指定可信的模型接口",
        )
    })?;
    AiConfig::new(&s.endpoint, &s.model, &s.key)
}

#[cfg(test)]
mod tests {
    use super::*;
    const URL: &str = "http://127.0.0.1:11434/v1/chat/completions";
    const KEY: &str = "credential-for-local-unit-test";
    #[test]
    fn private_model_settings_are_scoped_to_profile_and_bound_to_the_endpoint() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let d = a.path();
        let saved = save(d, Revision::default(), URL, "test", KEY, false).unwrap();
        let raw = fs::read(d.join(FILE)).unwrap();
        assert!(!raw.windows(KEY.len()).any(|w| w == KEY.as_bytes()));
        assert!(saved.has_key && summary(d).unwrap().has_key);
        assert!(!summary(b.path()).unwrap().revision.exists());
        assert!(
            save(
                d,
                saved.revision,
                "https://example.test/v1/chat/completions",
                "other",
                "",
                true
            )
            .is_err()
        );
        assert_eq!(configured(d).unwrap().model(), "test");
        let next = save(d, saved.revision, URL, "other", "", true).unwrap();
        assert_eq!(read(d).unwrap().unwrap().key, KEY);
        let no_key = save(d, next.revision, URL, "test", "", false).unwrap();
        assert!(!no_key.has_key);
        clear(d, no_key.revision).unwrap();
        assert!(configured(d).is_err());
    }

    #[test]
    fn stale_editor_cannot_overwrite_clear_or_revive_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let absent = summary(d).unwrap().revision;
        let v1 = save(d, absent, URL, "demo", KEY, false).unwrap().revision;
        assert!(save(d, absent, URL, "second", "", false).is_err());
        let v2 = save(d, v1, URL, "demo", "different-token", false)
            .unwrap()
            .revision;
        assert!(v1 != v2);
        for (key, reuse) in [("", true), ("third-token", false)] {
            assert!(matches!(save(d,v1,URL,"stale",key,reuse),Err(e) if e.code=="MODEL_CONFLICT"));
        }
        assert_eq!(clear(d, v1).unwrap_err().code, "MODEL_CONFLICT");
        assert_eq!(read(d).unwrap().unwrap().key, "different-token");
        clear(d, v2).unwrap();
        assert!(save(d, v2, URL, "stale", KEY, false).is_err());
        assert!(!d.join(FILE).exists());
    }

    #[test]
    fn damaged_profile_only_allows_confirmed_clear_of_same_file() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        fs::write(d.join(FILE), b"invalid").unwrap();
        assert!(configured(d).is_err());
        let first = summary(d).unwrap();
        assert!(first.damaged);
        assert!(save(d, first.revision, URL, "test", "", false).is_err());
        fs::write(d.join(FILE), b"changed").unwrap();
        assert!(clear(d, first.revision).is_err());
        let current = summary(d).unwrap();
        clear(d, current.revision).unwrap();
        assert!(!d.join(FILE).exists());
    }

    #[test]
    fn simultaneous_editor_writes_are_exclusive() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let handle = lock(d).unwrap();
        assert!(save(d, Revision::default(), URL, "test", KEY, false).is_err());
        drop(handle);
        save(d, Revision::default(), URL, "test", KEY, false).unwrap();
    }
}
