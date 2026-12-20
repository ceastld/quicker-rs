use crate::keys;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Write, path::PathBuf};

pub const DEFAULT: &str = include_str!("../assets/default.json");

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Open,
    Keys,
    Text,
    Flow,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Action {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub uid: String,
    pub name: String,
    pub kind: Kind,
    pub value: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub alias: String,
}

impl Action {
    pub fn key(&self) -> String {
        use sha2::{Digest, Sha256};
        if self.kind == Kind::Flow {
            return format!("file:{}", self.value);
        }
        if !self.uid.is_empty() {
            return format!("local:{}", self.uid);
        }
        format!(
            "local:{:x}",
            Sha256::digest(serde_json::to_vec(self).expect("本地动作序列化"))
        )
    }
    pub fn validate(&self) -> Result<(), String> {
        if !self.uid.is_empty()
            && (self.uid.len() != 64 || !self.uid.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return Err("动作标识格式无效".into());
        }
        if self.name.trim().is_empty() || self.value.is_empty() || self.value.contains('\0') {
            return Err("请填写名称和动作内容".into());
        }
        if [&self.name, &self.alias, &self.app, &self.value]
            .iter()
            .any(|s| s.encode_utf16().count() > 4096 || s.contains('\0'))
        {
            return Err("单项内容不能超过 4096 个 UTF-16 单元或包含空字符".into());
        }
        match self.kind {
            Kind::Open if self.value.trim().is_empty() || self.value.contains(['\n', '\r']) => {
                Err("请填写单行路径或网址".into())
            }
            Kind::Keys => keys::parse(&self.value).map(|_| ()),
            Kind::Flow
                if !std::path::Path::new(&self.value).is_absolute()
                    || !self.value.to_ascii_lowercase().ends_with(".json") =>
            {
                Err("请填写组合动作 JSON 文件的绝对路径".into())
            }
            _ => Ok(()),
        }
    }

    pub fn matches(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        self.name.to_lowercase().contains(query)
            || self.alias.to_lowercase().contains(query)
            || (self.kind != Kind::Text && self.value.to_lowercase().contains(query))
    }
}

/// 只保存动作引用。删除动作页不会删除动作，也不会把 Next 正文复制到本地配置。
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app: String,
    pub keys: Vec<String>,
}

impl Page {
    pub fn validate(pages: &[Self]) -> Result<(), String> {
        use std::collections::HashSet;
        if pages.len() > 128 {
            return Err("最多可以创建 128 个动作页".into());
        }
        let mut names = HashSet::new();
        for page in pages {
            let name = page.name.trim();
            let app = page.app.trim();
            if name.is_empty()
                || name.chars().count() > 32
                || name.chars().any(char::is_control)
                || name != page.name
            {
                return Err("页名需要 1 到 32 个字符，首尾不能有空格".into());
            }
            if app != page.app
                || app.chars().count() > 255
                || app.chars().any(char::is_control)
                || app.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
                || (!app.is_empty()
                    && (!app.to_ascii_lowercase().ends_with(".exe") || app.len() <= 4))
            {
                return Err("请填写进程名，例如 notepad.exe，留空则全局可用".into());
            }
            if !names.insert((app.to_ascii_lowercase(), name.to_lowercase())) {
                return Err("同一应用下的动作页不能重名".into());
            }
            let mut keys = HashSet::new();
            if page.keys.len() > 512 || page.keys.iter().any(|k| k.is_empty() || !keys.insert(k)) {
                return Err("每页最多 512 个动作，动作不能重复或为空".into());
            }
        }
        Ok(())
    }
    pub fn applies(&self, app: &str) -> bool {
        self.app.is_empty() || self.app.eq_ignore_ascii_case(app)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub hotkey: String,
    #[serde(default)]
    pub middle_click: bool,
    pub actions: Vec<Action>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<Page>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<String, Action>,
}

impl Config {
    pub fn parse(source: &str) -> Result<Self, String> {
        let cfg: Self = serde_json::from_str(source.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("配置错误 · {e}"))?;
        if keys::parse(&cfg.hotkey)?.modifiers == 0 {
            return Err("全局热键需要至少一个修饰键".into());
        }
        Page::validate(&cfg.pages)?;
        for (i, action) in cfg.actions.iter().chain(cfg.bindings.values()).enumerate() {
            action
                .validate()
                .map_err(|e| format!("第 {} 个动作 · {e}", i + 1))?;
        }
        Ok(cfg)
    }

    // 进程专属动作排在全局动作之前，保持各组内的配置顺序。
    pub fn indices(&self, app: &str, query: &str) -> Vec<usize> {
        let query = query.to_lowercase();
        let mut local = vec![];
        let mut global = vec![];
        for (i, action) in self.actions.iter().enumerate() {
            if action.matches(&query) {
                if action.app.is_empty() {
                    global.push(i);
                } else if action.app.eq_ignore_ascii_case(app) {
                    local.push(i);
                }
            }
        }
        local.extend(global);
        local
    }
}

pub struct Store {
    pub path: PathBuf,
    pub config: Config,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            config: Config::parse(DEFAULT).expect("默认配置无效"),
        }
    }

    pub fn reload(&mut self) -> Result<(), String> {
        let read = || fs::read_to_string(&self.path).map_err(|e| format!("读取配置失败 · {e}"));
        if !self.path.exists() {
            fs::create_dir_all(self.path.parent().unwrap()).map_err(|e| e.to_string())?;
            self.write(&self.config, true)?;
        }
        self.config = Config::parse(&read()?)?;
        Ok(())
    }

    fn write(&self, config: &Config, create: bool) -> Result<(), String> {
        let save = || -> std::io::Result<()> {
            let mut file = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
            serde_json::to_writer_pretty(&mut file, config)?;
            writeln!(file)?;
            file.as_file().sync_all()?;
            if create {
                file.persist_noclobber(&self.path)?;
            } else {
                file.persist(&self.path)?;
            }
            Ok(())
        };
        save().map_err(|e| format!("写入配置失败 · {e}"))
    }

    pub fn change(&mut self, index: Option<usize>, action: Option<Action>) -> Result<(), String> {
        if index.is_some_and(|i| i >= self.config.actions.len()) {
            return Err("动作已不存在，请重新呼出面板".into());
        }
        if let Some(a) = &action {
            a.validate()?;
        }
        let mut next = self.config.clone();
        match (index, action) {
            (Some(i), Some(mut a)) => {
                let old = next.actions[i].key();
                if a.kind != Kind::Flow
                    && let Some(id) = old.strip_prefix("local:")
                {
                    a.uid = id.into();
                }
                next.actions[i] = a;
            }
            (Some(i), None) => {
                let old = next.actions.remove(i).key();
                if !next.actions.iter().any(|a| a.key() == old) {
                    next.pinned.retain(|k| *k != old);
                    for page in &mut next.pages {
                        page.keys.retain(|k| *k != old);
                    }
                }
            }
            (None, Some(a)) => next.actions.insert(0, a),
            (None, None) => return Ok(()),
        }
        self.commit(next)
    }
    pub fn pin(&mut self, key: &str, selected: bool) -> Result<(), String> {
        let mut next = self.config.clone();
        next.pinned.retain(|k| k != key);
        if selected {
            next.pinned.insert(0, key.to_owned())
        }
        self.commit(next)
    }

    pub fn replace_pages(&mut self, pages: Vec<Page>) -> Result<(), String> {
        Page::validate(&pages)?;
        let mut next = self.config.clone();
        next.pages = pages;
        self.commit(next)
    }

    pub fn bind(&mut self, key: String, action: Option<Action>) -> Result<(), String> {
        let mut next = self.config.clone();
        if let Some(action) = action {
            action.validate()?;
            next.bindings.insert(key, action);
        } else {
            next.bindings.remove(&key);
        }
        self.commit(next)
    }

    fn commit(&mut self, next: Config) -> Result<(), String> {
        let current = fs::read_to_string(&self.path).map_err(|e| e.to_string())?;
        if Config::parse(&current)? != self.config {
            return Err("配置已被外部修改，请重新呼出后再编辑".into());
        }
        self.write(&next, false)?;
        self.config = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn context_and_filter() {
        let mut cfg = Config::parse(DEFAULT).unwrap();
        let mut local = cfg.actions[0].clone();
        local.app = "APP.exe".into();
        let last = cfg.actions.len();
        cfg.actions.push(local);
        assert_eq!(cfg.indices("app.exe", "FZ"), [last, 0]);
        assert_eq!(cfg.indices("other.exe", "复制"), [0]);
        assert_eq!(cfg.indices("", "jsq"), [10]);
    }

    #[test]
    fn invalid_edits_never_destroy_good_config() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::new(dir.path().join("test.json"));
        s.reload().unwrap();
        let mut a = s.config.actions[0].clone();
        a.name = "新动作".into();
        s.change(None, Some(a.clone())).unwrap();
        s.reload().unwrap();
        assert_eq!(s.config.actions[0], a);
        fs::write(&s.path, "broken").unwrap();
        assert!(s.reload().is_err());
        assert!(s.change(Some(0), None).is_err());
        assert_eq!(s.config.actions[0], a);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), "broken");
    }

    #[test]
    fn rejects_unmodified_global_keys() {
        assert!(Config::parse(&DEFAULT.replace("Ctrl+Alt+Space", "A")).is_err());
    }

    #[test]
    fn avoids_overwriting_external_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new(dir.path().join("actions.json"));
        store.reload().unwrap();
        let external = DEFAULT.replace("复制", "复制内容");
        fs::write(&store.path, &external).unwrap();
        assert!(store.change(Some(0), None).is_err());
        assert_eq!(fs::read_to_string(&store.path).unwrap(), external);
        store.reload().unwrap();
        store.change(Some(0), None).unwrap();
        store.reload().unwrap();
        assert_eq!(store.config.actions[0].name, "粘贴");
    }
}
