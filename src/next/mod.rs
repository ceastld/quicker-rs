//! Quicker Next 工作台协议。仅拉取数据，运行时不依赖工作台。
pub(crate) mod cache;
mod http;
mod mapping;
#[cfg(test)]
mod tests;

pub use cache::{clear, load};
pub use http::{pull, validate_origin};
pub use mapping::Library;
pub(crate) use mapping::sendkeys;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use zeroize::Zeroizing;

pub const LOCAL: &str = "http://127.0.0.1:5088";
pub const WEB: &str = "https://quicker.alinko.cc";

pub enum Auth {
    Password {
        username: String,
        password: Zeroizing<String>,
    },
    Token(Zeroizing<String>),
    Session,
}

pub struct Login {
    pub origin: String,
    pub auth: Auth,
    pub remember: bool,
}

impl Login {
    pub fn refresh(prior: &Snapshot) -> Self {
        Self {
            origin: prior.origin.clone(),
            auth: Auth::Session,
            remember: prior.remembered(),
        }
    }
}

#[derive(Debug)]
pub enum Failure {
    Expired,
    Other(String),
}
impl From<String> for Failure {
    fn from(e: String) -> Self {
        Self::Other(e)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct User {
    #[serde(default)]
    pub name: String,
    pub username: String,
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
    // 未选择“记住登录”时，进程退出后不再保留凭据。
    #[serde(skip)]
    transient: Option<Credentials>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<User>,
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
        self.credentials().is_some()
    }
    pub fn remembered(&self) -> bool {
        self.session.is_some()
    }
    fn credentials(&self) -> Option<&Credentials> {
        self.session.as_ref().or(self.transient.as_ref())
    }
    pub fn expire(&mut self) {
        self.session = None;
        self.transient = None;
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
    #[serde(default, rename = "markerColor")]
    marker_color: String,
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
        Self::with_profile(snapshot, None)
    }
    pub fn with_profile(snapshot: Snapshot, profile: Option<&std::path::Path>) -> Self {
        let library = Arc::new(Library::with_profile(&snapshot, profile));
        Self {
            snapshot: Arc::new(snapshot),
            library,
        }
    }
}

pub fn forget(path: &std::path::Path, old: Option<&Snapshot>) -> Result<String, String> {
    // 即使状态文件损坏，也必须尝试清除会话文件和服务端登录。
    let cache_result = clear(path);
    let state_result = match (old, path.parent()) {
        (Some(data), Some(profile)) => crate::state_store::clear_next_in(profile, &data.scope),
        _ => Ok(()),
    };
    let revoked = old.is_none_or(http::disconnect);
    cache_result?;
    let mut message = String::from("已退出并清除本机账号缓存");
    if let Err(e) = state_result {
        message.push_str(&format!(" · 动作状态未清除（{e}）"))
    }
    if !revoked {
        message.push_str(" · 未能确认服务端会话已撤销")
    }
    Ok(message)
}

pub fn end_temporary_session(old: &Snapshot) {
    if old.transient.is_some() {
        http::disconnect(old);
    }
}
