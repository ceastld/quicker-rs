//! 常驻端与同目录 GPUI 子进程之间的匿名管道消息。只传递展示所需字段。
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub trigger: String,
    pub target: String,
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub param: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub kind: String,
    pub available: bool,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum View {
    Manage,
    Panel,
    Refresh,
    Saved,
    Error,
    Imported,
    LocalSaved,
    LocalRemoved,
    PageSaved,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Section {
    pub id: String,
    pub name: String,
    pub color: Option<u32>,
    pub keys: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub view: View,
    pub epoch: u64,
    pub entries: Vec<Entry>,
    pub bindings: Vec<Binding>,
    pub account: String,
    pub app: String,
    pub paused: bool,
    pub syncing: bool,
    pub status: String,
    pub selected: String,
    pub local: std::collections::BTreeMap<String, crate::config::Action>,
    pub pinned: Vec<String>,
    pub pages: Vec<crate::config::Page>,
    pub sections: Vec<Section>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Action {
    Manage,
    Hide,
    Pick(String),
    Pause,
    Reload,
    Studio,
    Account,
    Sync,
    Import,
    Local(
        Option<Box<crate::config::Action>>,
        Option<Box<crate::config::Action>>,
    ),
    Pin(String, bool),
    Pages(Vec<crate::config::Page>, Vec<crate::config::Page>),
    Save(Option<Binding>, Binding),
    Remove(Binding),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Command {
    pub epoch: u64,
    pub action: Action,
}
