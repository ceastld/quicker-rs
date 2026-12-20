//! 桌面动作状态单独保存。持久化边界只接收引擎提交的 saveState 和 statestorage 键。
//! 各命名空间都有稳定的锁文件。重新读盘、合并增量、替换密文和注销清空共用同一把锁。
use crate::next::cache::dpapi;
use quicker_engine::{Error, Result, StateSnapshot, StateStore, StateValues, Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use zeroize::Zeroizing;

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;

fn default_profile() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| PathBuf::from(base).join("QuickerRS"))
}

pub fn local(path: &Path) -> Arc<dyn StateStore> {
    Arc::new(Store::local(default_profile(), path))
}
pub fn local_in(profile: &Path, path: &Path) -> Arc<dyn StateStore> {
    Arc::new(Store::local(Some(profile.to_owned()), path))
}
/// account 取 Next 快照中的账号作用域，绝不传入登录凭据或快照正文。
pub fn next(account: &str) -> Arc<dyn StateStore> {
    Arc::new(Store::next(default_profile(), account))
}
pub fn next_in(profile: &Path, account: &str) -> Arc<dyn StateStore> {
    Arc::new(Store::next(Some(profile.to_owned()), account))
}
pub fn clear_next(account: &str) -> Result<()> {
    Store::next(default_profile(), account).clear()
}
pub fn clear_next_in(profile: &Path, account: &str) -> Result<()> {
    Store::next(Some(profile.to_owned()), account).clear()
}

struct Store {
    profile: Option<PathBuf>,
    scope: String,
    // 已装载过的旧引擎不能在注销后重新写入。
    generation: OnceLock<u64>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Persisted {
    version: u8,
    scope: String,
    generation: u64,
    entries: Vec<(String, String, Value)>,
}

fn storage(msg: impl Into<String>) -> Error {
    Error::new("STATE_STORAGE", msg)
}
fn ioerr(e: io::Error) -> Error {
    storage(format!("读写动作状态失败 · {e}"))
}
fn conflict() -> Error {
    Error::new("STATE_CONFLICT", "动作状态已变更或账号已退出，请重新加载")
}
fn invalid() -> Error {
    storage("动作状态格式无效或不属于当前作用域，未覆盖原文件")
}
fn limit() -> Error {
    Error::new("LIMIT", "动作状态超过容量上限")
}
fn valid_key(id: &str, key: &str) -> bool {
    key.starts_with("state:")
        || !id.is_empty() && key.strip_prefix("var:").is_some_and(|k| !k.is_empty())
}

impl Store {
    fn local(profile: Option<PathBuf>, path: &Path) -> Self {
        let mut digest = Sha256::new();
        let path = std::path::absolute(path).unwrap_or_default();
        for unit in path.as_os_str().encode_wide() {
            digest.update(unit.to_le_bytes())
        }
        let scope = if path.as_os_str().is_empty() {
            String::new()
        } else {
            format!("local-{:x}", digest.finalize())
        };
        Self {
            profile,
            scope,
            generation: OnceLock::new(),
        }
    }
    fn next(profile: Option<PathBuf>, account: &str) -> Self {
        let scope = if account.trim().is_empty() {
            String::new()
        } else {
            format!("next-{:x}", Sha256::digest(account.as_bytes()))
        };
        Self {
            profile,
            scope,
            generation: OnceLock::new(),
        }
    }

    fn directory(&self) -> Result<PathBuf> {
        if self.scope.is_empty() {
            return Err(storage("无法区分状态所属账号或本地文件"));
        }
        let profile = self
            .profile
            .as_ref()
            .filter(|path| path.is_absolute())
            .ok_or_else(|| storage("状态目录必须是绝对路径"))?;
        Ok(profile.join("state-v1"))
    }

    fn lock(&self) -> Result<File> {
        let dir = self.directory()?;
        // 先验证已有的父级，再逐层创建目录。拒绝借助联接点在配置目录外建文件。
        let profile = dir.parent().ok_or_else(invalid)?;
        let parent = profile.parent().ok_or_else(invalid)?;
        quicker_engine::files::metadata(parent, ".")?;
        for path in [profile, dir.as_path()] {
            if !matches!(
                path.components().next_back(),
                Some(std::path::Component::Normal(_))
            ) {
                return Err(invalid());
            }
            match fs::create_dir(path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(ioerr(e)),
            }
            quicker_engine::files::metadata(path, ".")?;
        }
        let name = format!("{}.lock", self.scope);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(dir.join(name))
            .map_err(ioerr)?;
        let meta = file.metadata().map_err(ioerr)?;
        if !meta.is_file() || meta.file_attributes() & 0x441400 != 0 {
            return Err(invalid());
        }
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::WouldBlock) if start.elapsed() < Duration::from_secs(3) => {
                    thread::sleep(Duration::from_millis(10))
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(storage("其他执行器正在保存动作状态，请稍后重试"));
                }
                Err(TryLockError::Error(e)) => return Err(ioerr(e)),
            }
        }
    }

    fn read(&self) -> Result<StateSnapshot> {
        let dir = self.directory()?;
        let name = format!("{}.bin", self.scope);
        match dir.join(&name).symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(StateSnapshot::default()),
            Err(e) => return Err(ioerr(e)),
            Ok(m) if m.len() > MAX_BYTES as u64 => return Err(limit()),
            _ => {}
        }
        let mut bytes = quicker_engine::files::read_bytes(&dir, &name, MAX_BYTES as u64)?;
        let plain = Zeroizing::new(dpapi(&mut bytes, false).map_err(storage)?);
        let data: Persisted = serde_json::from_slice(&plain).map_err(|_| invalid())?;
        if data.scope != self.scope || data.version != 1 || data.entries.len() > MAX_ENTRIES {
            return Err(invalid());
        }
        let mut values = StateValues::new();
        for (id, key, value) in data.entries {
            if !valid_key(&id, &key) || values.insert((id, key), value).is_some() {
                return Err(invalid());
            }
        }
        Ok(StateSnapshot {
            generation: data.generation,
            values,
        })
    }

    fn write(&self, snapshot: StateSnapshot) -> Result<()> {
        if snapshot.values.len() > MAX_ENTRIES {
            return Err(limit());
        }
        let dir = self.directory()?;
        let data = Persisted {
            scope: self.scope.clone(),
            version: 1,
            generation: snapshot.generation,
            entries: snapshot
                .values
                .into_iter()
                .map(|((id, key), value)| (id, key, value))
                .collect(),
        };
        let mut plain = Zeroizing::new(serde_json::to_vec(&data).map_err(|_| invalid())?);
        if plain.len() > MAX_BYTES {
            return Err(limit());
        }
        let bytes = dpapi(&mut plain, true).map_err(storage)?;
        if bytes.len() > MAX_BYTES {
            return Err(limit());
        }
        let mut temp = tempfile::NamedTempFile::new_in(&dir).map_err(ioerr)?;
        temp.write_all(&bytes).map_err(ioerr)?;
        temp.as_file().sync_all().map_err(ioerr)?;
        temp.persist(dir.join(format!("{}.bin", self.scope)))
            .map_err(|e| ioerr(e.error))?;
        Ok(())
    }

    fn clear(&self) -> Result<()> {
        let _lock = self.lock()?;
        let previous = self.read()?;
        let generation = previous.generation.checked_add(1).ok_or_else(limit)?;
        self.write(StateSnapshot {
            generation,
            ..Default::default()
        })
    }
    fn current(&self) -> Result<StateSnapshot> {
        let state = self.read()?;
        if *self.generation.get_or_init(|| state.generation) != state.generation {
            return Err(conflict());
        }
        Ok(state)
    }
}

impl StateStore for Store {
    fn load(&self) -> Result<StateSnapshot> {
        let _lock = self.lock()?;
        self.current()
    }

    fn commit(&self, base: &StateSnapshot, changes: &StateValues) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        if changes.keys().any(|(id, key)| !valid_key(id, key)) {
            return Err(invalid());
        }
        let _lock = self.lock()?;
        let mut latest = self.current()?;
        if latest.generation != base.generation {
            return Err(conflict());
        }
        for (key, value) in changes {
            if latest.values.get(key) != base.values.get(key) {
                return Err(conflict());
            }
            if key.1.starts_with("state:") && value.is_null() {
                latest.values.remove(key);
            } else {
                latest.values.insert(key.clone(), value.clone());
            }
        }
        self.write(latest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quicker_engine::{Engine, MemoryHost, Options, Program};
    use serde_json::json;
    use tempfile::tempdir;

    fn update(key: &str, value: Value) -> StateValues {
        StateValues::from([((String::new(), format!("state:{key}")), value)])
    }

    #[test]
    fn state_store_encrypts_and_isolates_accounts_profiles_and_local_files() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("profile");
        let account = next_in(&root, "account-a");
        assert!(!root.exists());
        let values = update("global", json!("private-plaintext-value"));
        account.commit(&account.load().unwrap(), &values).unwrap();
        let other = next_in(&root, "account-b");
        assert_eq!(next_in(&root, "account-a").load().unwrap().values, values);
        assert!(other.load().unwrap().values.is_empty());
        assert!(
            next_in(dir.path(), "account-a")
                .load()
                .unwrap()
                .values
                .is_empty()
        );
        let local = local_in(&root, &root.join("a.json"));
        assert!(local.load().unwrap().values.is_empty());
        local.commit(&local.load().unwrap(), &values).unwrap();
        assert!(
            local_in(&root, &root.join("b.json"))
                .load()
                .unwrap()
                .values
                .is_empty()
        );
        let files: Vec<_> = fs::read_dir(root.join("state-v1"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|path| path.extension().unwrap() == "bin")
            .collect();
        assert_eq!(files.len(), 2);
        for file in &files {
            assert!(
                !file
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .contains("account-a")
            );
            let data = fs::read(file).unwrap();
            assert!(
                !data
                    .windows(b"private-plaintext-value".len())
                    .any(|s| s == b"private-plaintext-value")
            );
        }
        let src = files
            .iter()
            .find(|p| {
                p.file_stem()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("next-")
            })
            .unwrap();
        let other_scope = Store::next(Some(root.clone()), "account-b").scope;
        fs::copy(
            src,
            root.join("state-v1").join(format!("{other_scope}.bin")),
        )
        .unwrap();
        assert!(other.load().is_err());
    }

    #[test]
    fn state_store_merges_disjoint_commits_and_refuses_stale_updates() {
        let dir = tempdir().unwrap();
        let a = next_in(dir.path(), "A");
        let b = next_in(dir.path(), "A");
        let initial = a.load().unwrap();
        thread::scope(|s| {
            let one = s.spawn(|| a.commit(&initial, &update("one", json!(1))));
            let two = s.spawn(|| b.commit(&initial, &update("two", json!(2))));
            one.join().unwrap().unwrap();
            two.join().unwrap().unwrap();
        });
        let latest = a.load().unwrap();
        assert_eq!(latest.values.len(), 2);
        let mut stale = update("one", json!(3));
        stale.extend(update("three", json!(3)));
        assert_eq!(
            b.commit(&initial, &stale).unwrap_err().code,
            "STATE_CONFLICT"
        );
        assert_eq!(a.load().unwrap().values, latest.values);
        let bad =
            StateValues::from([(("action".to_owned(), "session".to_owned()), json!("secret"))]);
        assert!(a.commit(&latest, &bad).is_err());
        assert_eq!(a.load().unwrap().values, latest.values);
        b.commit(&latest, &update("one", Value::Null)).unwrap();
        assert_eq!(a.load().unwrap().values, update("two", json!(2)));
    }

    #[test]
    fn state_store_rejects_damage_without_replacing_ciphertext() {
        let dir = tempdir().unwrap();
        let store = Store::next(Some(dir.path().to_owned()), "test");
        let base = store.load().unwrap();
        let path = store
            .directory()
            .unwrap()
            .join(format!("{}.bin", store.scope));
        fs::write(&path, b"invalid").unwrap();
        assert!(store.load().is_err());
        assert!(store.commit(&base, &update("one", json!(1))).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"invalid");
    }
    #[test]
    fn state_store_process_helper() {
        // 父测试只重入本测试二进制，当前目录由父进程设置为专属临时目录。
        let Ok(key) = std::env::var("QUICKER_RS_STATE_TEST_KEY") else {
            return;
        };
        assert!(matches!(key.as_str(), "A" | "B"));
        let profile = std::env::current_dir().unwrap();
        assert!(profile.join("test-guard").is_file());
        next_in(&profile, "test")
            .commit(&StateSnapshot::default(), &update(&key, json!(key)))
            .unwrap();
    }
    #[test]
    fn state_store_merges_independent_processes() {
        use std::{os::windows::process::CommandExt, process::Command};
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("test-guard"), b"").unwrap();
        let children = ["A", "B"].map(|key| {
            Command::new(std::env::current_exe().unwrap())
                .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
                .current_dir(dir.path())
                .env("QUICKER_RS_STATE_TEST_KEY", key)
                .args(["--exact", "state_store::tests::state_store_process_helper"])
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        });
        for child in children {
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
        }
        let actual = next_in(dir.path(), "test").load().unwrap();
        let mut expected = update("A", json!("A"));
        expected.extend(update("B", json!("B")));
        assert_eq!(actual.values, expected);
    }
    #[test]
    fn state_store_logout_blocks_old_snapshots() {
        let dir = tempdir().unwrap();
        let a = next_in(dir.path(), "A");
        let b = next_in(dir.path(), "B");
        let original = a.load().unwrap();
        let value = update("x", json!(4));
        a.commit(&original, &value).unwrap();
        b.commit(&b.load().unwrap(), &value).unwrap();
        clear_next_in(dir.path(), "A").unwrap();
        assert_eq!(a.load().unwrap_err().code, "STATE_CONFLICT");
        let fresh = next_in(dir.path(), "A");
        assert_eq!(
            fresh.commit(&original, &value).unwrap_err().code,
            "STATE_CONFLICT"
        );
        assert!(fresh.load().unwrap().values.is_empty());
        assert_eq!(b.load().unwrap().values, value);
    }

    #[test]
    fn state_store_writes_only_explicit_successful_changes() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let run = |id: &str, source: Value| {
            let mut engine = Engine::new();
            engine.set_state_store(next_in(root, "A"));
            engine
                .register(id, Program::compile(&source.to_string()).unwrap())
                .unwrap();
            engine.run(id, &Options::default(), &mut MemoryHost::default())
        };
        run("simple", json!({"steps":[{"stepRunnerKey":"sys:stop"}]})).unwrap();
        assert!(!root.join("state-v1").exists());
        let action = json!({"variables":[{"key":"n","type":12,"saveState":true},{"key":"ordinary","type":0}],"steps":[
            {"stepRunnerKey":"sys:assign","inputParams":{"input":"sensitive"},"outputParams":{"output":"ordinary"}},
            {"stepRunnerKey":"sys:assign","inputParams":{"input":"$={n}+1"},"outputParams":{"output":"n"}},
            {"stepRunnerKey":"sys:statestorage","inputParams":{"type":"saveGlobalState","key":"shared","value":"hello"}},
            {"stepRunnerKey":"sys:stop","inputParams":{"return":"$={n}"}}
        ]});
        assert_eq!(run("action", action.clone()).unwrap().return_value, 1);
        assert_eq!(run("action", action.clone()).unwrap().return_value, 2);
        let store = next_in(root, "A");
        let before = store.load().unwrap();
        assert_eq!(before.values.len(), 2);
        assert_eq!(before.values[&("action".into(), "var:n".into())], 2);
        let mut failing = action.clone();
        failing["steps"][2]["inputParams"]["value"] = json!("wrong");
        failing["steps"][3]["inputParams"]["isError"] = json!(true);
        assert!(run("action", failing).is_err());
        assert_eq!(store.load().unwrap().values, before.values);
        let read = json!({"variables":[{"key":"v","type":0}],"steps":[
            {"stepRunnerKey":"sys:statestorage","inputParams":{"type":"readGlobalState","key":"shared"},"outputParams":{"value":"v"}},
            {"stepRunnerKey":"sys:stop","inputParams":{"return":"$={v}"}}
        ]});
        assert_eq!(run("different", read).unwrap().return_value, "hello");
    }
}
