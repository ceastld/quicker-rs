//! Quicker Next 工作台协议。仅拉取数据，运行时不依赖工作台。
mod cache;
mod http;
mod mapping;
#[cfg(test)]
mod tests;

pub use cache::{clear, load};
pub use http::{pull, validate_origin};
pub use mapping::Library;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const LOCAL: &str = "http://127.0.0.1:5088";
pub const WEB: &str = "https://quicker.alinko.cc";

pub struct Login {
    pub origin: String,
    pub token: String,
    pub remember: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Credentials {
    cookie: String,
    tag: String,
}

#[derive(Deserialize, Serialize)]
pub struct Snapshot {
    pub origin: String,
    scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<Credentials>,
    items: Vec<Document>,
    scenes: Vec<Scene>,
    #[serde(default)]
    skipped: usize,
    pub synced_at: String,
}

impl Snapshot {
    pub fn source(&self, id: &str) -> Option<&str> {
        self.items
            .iter()
            .find(|doc| doc.meta.kind == 1 && doc.meta.id.eq_ignore_ascii_case(id))
            .map(|doc| doc.content.as_str())
    }
    pub fn connected(&self) -> bool {
        self.session.is_some()
    }
    pub fn summary(&self) -> String {
        let actions = self.items.iter().filter(|d| d.meta.kind == 1).count();
        let mut result = format!(
            "{} 个动作 · {} 个子程序 · {} 个场景",
            actions,
            self.items.len() - actions,
            self.scenes.len()
        );
        if self.skipped > 0 {
            result.push_str(&format!(" · 跳过 {} 个场景", self.skipped));
        }
        result
    }
}

#[derive(Deserialize, Serialize)]
struct Meta {
    key: String,
    id: String,
    etag: String,
    #[serde(rename = "type")]
    kind: u8,
    title: String,
}

#[derive(Deserialize, Serialize)]
pub struct Document {
    meta: Meta,
    // 保留正文原串，包括未知字段、嵌套 JSON 和大整数。
    content: String,
}

#[derive(Deserialize, Serialize)]
struct Scene {
    exe: String,
    name: String,
    groups: Vec<Group>,
    entries: Vec<Entry>,
}
#[derive(Deserialize, Serialize)]
struct Group {
    id: String,
    name: String,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    action_id: String,
    group_id: Option<String>,
    #[serde(default)]
    is_pinned: bool,
}

pub enum Request {
    Cancel,
    Clear,
    Pull(Login),
}

pub struct State {
    pub snapshot: Arc<Snapshot>,
    pub library: Arc<Library>,
}
impl State {
    pub fn new(snapshot: Snapshot) -> Self {
        let library = Arc::new(Library::compile(&snapshot));
        Self {
            snapshot: Arc::new(snapshot),
            library,
        }
    }
}

pub fn forget(path: &std::path::Path, old: Option<&Snapshot>) -> Result<(), String> {
    clear(path)?;
    if let Some(old) = old {
        http::disconnect(old);
    }
    Ok(())
}
