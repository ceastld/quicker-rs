//! 将 Quicker 组合动作 JSON 编译为可复用的程序。系统输入输出由调用方提供。
#[cfg(not(target_arch = "wasm32"))]
pub mod ai;
mod data;
#[cfg(not(target_arch = "wasm32"))]
mod database;
mod dates;
#[cfg(not(target_arch = "wasm32"))]
mod excel;
mod expr;
#[cfg(not(target_arch = "wasm32"))]
pub mod files;
#[cfg(not(target_arch = "wasm32"))]
pub mod images;
mod model;
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
#[cfg(not(target_arch = "wasm32"))]
mod network;
#[cfg(not(target_arch = "wasm32"))]
mod pdf;
mod runtime;
#[cfg(not(target_arch = "wasm32"))]
mod script;
mod steps;
mod tables;
mod value;

pub use model::Program;
pub use runtime::Engine;
use serde::Serialize;
pub use serde_json::{Map, Value};
use std::{
    fmt,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};
pub type Values = Map<String, Value>;
pub type StateValues = std::collections::HashMap<(String, String), Value>;
#[derive(Debug, Default)]
pub struct StateSnapshot {
    pub generation: u64,
    pub values: StateValues,
}
pub trait StateStore: Send + Sync {
    fn load(&self) -> Result<StateSnapshot>;
    fn commit(&self, base: &StateSnapshot, changes: &StateValues) -> Result<()>;
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub scope: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub runner: String,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            scope: String::new(),
            path: String::new(),
            runner: String::new(),
        }
    }
    pub fn step(message: impl Into<String>) -> Self {
        Self::new("STEP_FAILED", message)
    }
    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new("INVALID_ACTION", message)
    }
    fn at(mut self, scope: &str, path: &str, runner: &str) -> Self {
        if self.path.is_empty() {
            self.scope = scope.to_owned();
            self.path = path.to_owned();
            self.runner = runner.to_owned();
        }
        self
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.path.is_empty() {
            write!(f, "{} {} [{}] ", self.scope, self.path, self.runner)?;
        }
        f.write_str(&self.message)
    }
}
impl std::error::Error for Error {}

#[derive(Clone)]
pub struct Options {
    pub inputs: Values,
    pub param: String,
    pub max_steps: usize,
    pub max_depth: usize,
    pub timeout: Duration,
    pub cancel: Arc<AtomicBool>,
    pub trace: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            inputs: Values::new(),
            param: String::new(),
            max_steps: 100_000,
            max_depth: 32,
            timeout: Duration::from_secs(30),
            cancel: Arc::default(),
            trace: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    Clipboard {
        text: String,
    },
    #[serde(rename = "output")]
    Text {
        text: String,
        #[serde(skip)]
        method: String,
    },
    Notify {
        title: String,
        message: String,
        #[serde(rename = "type")]
        level: String,
    },
    Log {
        message: String,
    },
    OpenUrl {
        url: String,
    },
    SendKeys {
        keys: String,
    },
}

#[derive(Debug, Serialize)]
pub struct Trace {
    pub step: usize,
    pub depth: usize,
    pub scope: String,
    pub path: String,
    pub runner: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub return_value: Value,
    pub outputs: Values,
    pub variables: Values,
    pub events: Vec<Event>,
    pub steps: usize,
    pub warnings: Vec<Error>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trace: Vec<Trace>,
}

/// 引擎不直接访问系统。宿主可拒绝读写，默认不提供目录和文件能力。
pub trait Host {
    /// 返回 true 时文件步骤和目录授权由宿主统一处理。兼容仅实现 files 与 file_info 的宿主。
    fn native_files(&self) -> bool {
        false
    }
    fn clipboard_sequence(&mut self) -> Result<u32> {
        Err(Error::new("PERMISSION", "该宿主未开放剪贴板监视"))
    }
    /// 仅由已登记的桌面步骤调用，离线宿主不访问系统窗口或文件。
    fn desktop(&mut self, runner: &str, _inputs: &Values) -> Result<Values> {
        Err(Error::new(
            "PERMISSION",
            format!("步骤 {runner} 需要 Windows 桌面宿主"),
        ))
    }
    /// 开启 trace 后，在步骤返回时观察已求值的参数和当前作用域。嵌套步骤先返回。
    fn after_step(
        &mut self,
        _step: &Trace,
        _inputs: &Values,
        _vars: &Values,
        _error: Option<&Error>,
    ) {
    }
    fn clipboard(&mut self) -> Result<String> {
        Err(Error::step("没有提供剪贴板文本"))
    }
    fn selection(&mut self) -> Result<String> {
        Err(Error::step("没有提供选中文本"))
    }
    fn emit(&mut self, event: &Event) -> Result<()>;
    fn files(&mut self, _path: &str, _pattern: &str) -> Result<Vec<String>> {
        Err(Error::new("PERMISSION", "宿主未开放目录读取"))
    }
    fn file_info(&mut self, _path: &str) -> Result<Values> {
        Err(Error::new("PERMISSION", "宿主未开放文件读取"))
    }
}

#[derive(Default)]
pub struct MemoryHost {
    pub clipboard: Option<String>,
    pub selection: Option<String>,
}
impl Host for MemoryHost {
    fn clipboard(&mut self) -> Result<String> {
        self.clipboard
            .clone()
            .ok_or_else(|| Error::step("没有提供剪贴板文本"))
    }
    fn selection(&mut self) -> Result<String> {
        self.selection
            .clone()
            .ok_or_else(|| Error::step("没有提供选中文本"))
    }
    fn emit(&mut self, event: &Event) -> Result<()> {
        if let Event::Clipboard { text } = event {
            self.clipboard = Some(text.clone());
        }
        Ok(())
    }
}
