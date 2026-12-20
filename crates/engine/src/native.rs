//! 命令行和 Windows 宿主共用的原生步骤，每次运行动作用一份授权。
pub use crate::network::origin;
use crate::{Error, Result, Values, database, images, network, runtime::Params};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
pub(crate) struct Control {
    cancel: Option<Arc<AtomicBool>>,
    deadline: Option<Instant>,
}
impl Control {
    pub fn stopped(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
            || self.deadline.is_some_and(|end| Instant::now() >= end)
    }
    pub fn check(&self) -> Result<()> {
        if self
            .cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
        {
            return Err(Error::new("CANCELLED", "动作已取消"));
        }
        if self.deadline.is_some_and(|end| Instant::now() >= end) {
            return Err(Error::new("TIMEOUT", "动作运行超时"));
        }
        Ok(())
    }
    pub fn cap(&self, requested: Duration) -> Duration {
        self.deadline.map_or(requested, |end| {
            requested.min(end.saturating_duration_since(Instant::now()))
        })
    }
}

#[derive(Default)]
pub struct Resources {
    pub ai: Option<crate::ai::AiConfig>,
    ai_origin: Option<String>,
    pub root: Option<PathBuf>,
    pub writable: bool,
    origins: Vec<String>,
    memory: Option<rusqlite::Connection>,
    workbooks: crate::excel::Session,
    control: Control,
}
impl Resources {
    pub fn for_run(opts: &crate::Options) -> Self {
        Self {
            control: Control {
                cancel: Some(opts.cancel.clone()),
                deadline: Instant::now().checked_add(opts.timeout),
            },
            ..Self::default()
        }
    }
    pub fn check(&self) -> Result<()> {
        self.control.check()
    }
    /// 桌面确认只授权配置好的模型。通用 HTTP 和下载仍需单独授权来源。
    pub fn enable_ai(&mut self, config: crate::ai::AiConfig) {
        self.ai_origin = Some(config.origin().to_owned());
        self.ai = Some(config);
    }
    pub fn needs_database_root(inputs: &Values) -> bool {
        !database::file(inputs).is_empty()
    }
    /// 返回 (需要工作区, 需要写入授权)，纯内存工作簿操作不访问磁盘。
    pub fn excel_access(inputs: &Values) -> (bool, bool) {
        match inputs.get("operation").and_then(crate::Value::as_str) {
            Some("save") => (true, true),
            Some("load") => (true, false),
            Some("readData")
                if inputs
                    .get("filepath")
                    .and_then(crate::Value::as_str)
                    .is_some_and(|s| !s.is_empty()) =>
            {
                (true, false)
            }
            _ => (false, false),
        }
    }
    pub fn allow_origin(&mut self, s: &str) -> Result<()> {
        let key = origin(s)?;
        if !self.origins.contains(&key) {
            self.origins.push(key)
        }
        Ok(())
    }
    pub fn allowed(&self, s: &str) -> bool {
        self.origins.iter().any(|key| key == s)
    }
    pub fn execute(&mut self, runner: &str, inputs: &Values) -> Result<Values> {
        self.check()?;
        let result = crate::files::scoped(self.control.clone(), || self.dispatch(runner, inputs));
        self.check()?;
        result
    }
    fn dispatch(&mut self, runner: &str, inputs: &Values) -> Result<Values> {
        let p = Params(inputs.clone());
        match runner {
            "ai" | "aitext" | "aiclassify" | "aiextract" | "aivision" => {
                let origins = if self.ai_origin.is_some() {
                    self.ai_origin.as_slice()
                } else {
                    &self.origins
                };
                crate::ai::execute(runner, &p, self.ai.as_ref(), origins, &self.control)
            }
            "pdf" => crate::pdf::execute(&p, self.root.as_deref(), self.writable, &self.control),
            "excelreadwrite" => {
                self.workbooks
                    .execute(&p, self.root.as_deref(), self.writable, &self.control)
            }
            "htmlextract" => network::extract(&p),
            "http" | "download" => network::request(
                &p,
                runner == "download",
                &self.origins,
                self.root.as_deref(),
                self.writable,
                &self.control,
            ),
            "dboperation" => {
                database::execute(&p, self.root.as_deref(), &mut self.memory, &self.control)
            }
            "dependencycheck" => {
                let root = self
                    .root
                    .as_deref()
                    .ok_or_else(|| Error::new("PERMISSION", "检查依赖包需要授权根目录"))?;
                let name = p.s("packagename", "");
                let version = p.s("packageversion", "");
                if name.is_empty()
                    || [&name, &version]
                        .iter()
                        .any(|v| v.starts_with('.') || v.contains(['\\', '/', ':', '\0']))
                {
                    return Err(Error::step("无效的依赖包名或版本"));
                }
                let path = PathBuf::from(name).join(version);
                if !crate::files::metadata(root, &path.to_string_lossy())?.is_dir() {
                    return Err(Error::step("找不到已安装的本地依赖包目录"));
                }
                Ok(Values::from_iter([(
                    "packagePath".into(),
                    root.join(path).to_string_lossy().into_owned().into(),
                )]))
            }
            "readfile" | "writetextfile" | "fileoperation" | "checkpathexists" | "zip"
            | "filesystemwatch" => {
                let root = self
                    .root
                    .as_deref()
                    .ok_or_else(|| Error::new("PERMISSION", "访问文件需要授权工作目录"))?;
                crate::files::execute(root, self.writable, runner, inputs)
            }
            "imageinfo" | "imgtobase64" | "imgprocess" | "createqrcode" | "readqrcode"
            | "writeimagefile" => {
                images::execute(runner, inputs, self.root.as_deref(), self.writable)
            }
            _ => Err(Error::new(
                "PERMISSION",
                format!("{runner} 需要 Windows 宿主"),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn enabling_model_keeps_http_and_download_separate() {
        let url = "https://model.example.test/v1/chat/completions";
        let config = crate::ai::AiConfig::new(url, "test-model", "").unwrap();
        let mut resources = Resources {
            ai: Some(config.clone()),
            ..Default::default()
        };
        // 使用不支持的请求模式检查授权顺序，测试期间不联网。
        let unsupported = json!({"stream":true});
        let params = unsupported.as_object().unwrap();
        assert_eq!(
            resources.execute("ai", params).unwrap_err().code,
            "PERMISSION"
        );
        resources.enable_ai(config.clone());
        assert_eq!(
            resources.execute("ai", params).unwrap_err().code,
            "INVALID_INPUT"
        );
        assert!(!resources.allowed(config.origin()));
        for kind in ["http", "download"] {
            let p = json!({"url":url,"skipcertverify":true});
            assert_eq!(
                resources
                    .execute(kind, p.as_object().unwrap())
                    .unwrap_err()
                    .code,
                "PERMISSION"
            );
        }
        resources.allow_origin(config.origin()).unwrap();
        assert!(resources.allowed(config.origin()));
    }
}
