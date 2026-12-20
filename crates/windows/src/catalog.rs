use crate::bindings::{Config, DEMO, Trigger};
use quicker_engine::{Engine, Options, Program};
use quicker_windows::{
    config::{Action, Kind},
    desktop::{self, Target},
    flow, next,
};
use std::{collections::HashMap, path::Path, sync::Arc};

#[derive(Clone)]
pub enum Plan {
    Panel,
    Basic(Action),
    Flow(Arc<Engine>, String),
}
impl Plan {
    pub fn run(
        self,
        param: String,
        target: Target,
        owner: isize,
        options: Options,
        profile: Option<&Path>,
    ) -> Result<usize, String> {
        match self {
            Self::Panel => Err("面板必须由界面线程调度".into()),
            Self::Basic(a) => {
                if !param.is_empty() {
                    return Err("普通动作不接收组合动作参数".into());
                }
                let run = quicker_engine::native::Resources::for_run(&options);
                run.check().map_err(|e| e.to_string())?;
                if a.kind == Kind::Open && !desktop::confirm_open(&a) {
                    return Err("已取消打开目标".into());
                }
                run.check().map_err(|e| e.to_string())?;
                target.run(a)?;
                Ok(1)
            }
            Self::Flow(engine, id) => {
                let opt = Options { param, ..options };
                let report = flow::run_with_profile(&engine, &id, target, owner, &opt, profile)
                    .map_err(|e| e.to_string())?;
                if let Some(e) = report.warnings.first() {
                    return Err(format!(
                        "执行完成，有 {} 条警告 · {e}",
                        report.warnings.len()
                    ));
                }
                Ok(report.steps)
            }
        }
    }
}
pub struct Choice {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub plan: Option<Plan>,
}

pub struct Catalog {
    pub local: Option<quicker_windows::config::Config>,
    profile: Option<std::path::PathBuf>,
    file_apps: HashMap<String, Vec<String>>,
    pub list: Vec<Choice>,
    index: HashMap<String, usize>,
    routes: HashMap<Trigger, HashMap<String, usize>>,
}
impl Catalog {
    pub fn new(state: Option<&next::State>, cfg: &Config) -> Self {
        Self::with_profile(state, cfg, None)
    }
    pub fn with_profile(state: Option<&next::State>, cfg: &Config, profile: Option<&Path>) -> Self {
        let mut engine = Engine::new();
        let p = Program::compile(include_str!("../../../assets/resident-demo.json"))
            .expect("内置动作格式");
        engine.register("ready", p).unwrap();
        let mut c = Self {
            local: None,
            profile: profile.map(Path::to_path_buf),
            file_apps: HashMap::new(),
            list: Vec::new(),
            index: HashMap::new(),
            routes: HashMap::new(),
        };
        c.push(Choice {
            key: DEMO.into(),
            title: "触发测试 · 显示当前时间".into(),
            detail: "内置动作 · 仅显示本机时间通知，不写入文本。".into(),
            plan: Some(Plan::Flow(Arc::new(engine), "ready".into())),
        });
        c.push(Choice {
            key: crate::bindings::PANEL.into(),
            title: "打开快捷动作面板".into(),
            detail: "在鼠标附近显示当前应用和通用动作，支持搜索和翻页。".into(),
            plan: Some(Plan::Panel),
        });
        if let Some(state) = state {
            for a in &state.library.actions {
                let plan = a
                    .flow
                    .as_ref()
                    .map(|id| Plan::Flow(state.library.engine.clone(), id.clone()))
                    .or_else(|| a.action.clone().map(Plan::Basic));
                let id = a.key.rsplit(':').next().unwrap_or("");
                let status = if plan.is_none() {
                    "暂不支持 · "
                } else {
                    ""
                };
                c.push(Choice {
                    key: format!("next:{}", a.key),
                    title: a.name.clone(),
                    detail: format!("{status}{}  {}  ·  {id}", a.operation, a.context),
                    plan,
                });
            }
        }
        for b in &cfg.bindings {
            if let Some(path) = b.target.strip_prefix("file:") {
                c.file(path);
            }
        }
        // 以稳定的动作身份关联本地配置，重排条目不能让旧快捷键执行另一个动作。
        let source = profile
            .map(|p| p.join("actions.json"))
            .filter(|p| p.exists());
        let raw = match source {
            Some(p) => std::fs::read_to_string(p).unwrap_or_default(),
            None => quicker_windows::config::DEFAULT.to_owned(),
        };
        if let Ok(local) = quicker_windows::config::Config::parse(&raw) {
            c.local = Some(local.clone());
            for item in local.actions {
                if item.kind == Kind::Flow {
                    let i = c.file(&item.value);
                    c.list[i].title = item.name;
                    if !item.alias.is_empty() {
                        c.list[i].detail.push_str(&format!("  {}", item.alias));
                    }
                    c.file_apps
                        .entry(format!("file:{}", item.value))
                        .or_default()
                        .push(item.app);
                    continue;
                }
                let key = item.key();
                if c.get(&key).is_some() {
                    continue;
                }
                c.push(Choice {
                    key,
                    title: item.name.clone(),
                    detail: format!(
                        "{}   {}   {}",
                        item.app,
                        item.alias,
                        if item.kind == Kind::Keys {
                            &item.value
                        } else {
                            ""
                        }
                    ),
                    plan: Some(Plan::Basic(item)),
                })
            }
        }
        c.route(cfg);
        c
    }
    fn push(&mut self, c: Choice) {
        self.index.insert(c.key.clone(), self.list.len());
        self.list.push(c);
    }
    pub fn file(&mut self, path: &str) -> usize {
        let key = format!("file:{path}");
        if let Some(&i) = self.index.get(&key) {
            return i;
        }
        let i = self.list.len();
        let title = Path::new(path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let res = if Path::new(path).is_absolute() && path.to_ascii_lowercase().ends_with(".json") {
            flow::local_engine_in(path, self.profile.as_deref()).map_err(|e| e.to_string())
        } else {
            Err("仅支持绝对路径的 JSON 文件".into())
        };
        let detail = res.as_ref().map_or_else(Clone::clone, |_| path.into());
        self.push(Choice {
            key,
            title,
            detail,
            plan: res.ok().map(|e| Plan::Flow(e, "main".into())),
        });
        i
    }
    pub fn get(&self, key: &str) -> Option<&Choice> {
        self.index.get(key).map(|&i| &self.list[i])
    }
    /// 同一文件可能在 actions.json 的多个应用下出现，未指定应用的条目全局可见。
    pub fn file_matches(&self, key: &str, app: &str) -> bool {
        self.file_apps.get(key).is_none_or(|apps| {
            apps.iter()
                .any(|name| name.is_empty() || name.eq_ignore_ascii_case(app))
        })
    }
    pub fn matches_app(&self, key: &str, app: &str) -> bool {
        match self.get(key).and_then(|c| c.plan.as_ref()) {
            Some(Plan::Basic(a)) => a.app.is_empty() || a.app.eq_ignore_ascii_case(app),
            Some(Plan::Flow(..)) => self.file_matches(key, app),
            Some(Plan::Panel) => true,
            None => false,
        }
    }
    pub fn active(&self, cfg: &Config) -> Vec<(Trigger, String)> {
        cfg.bindings
            .iter()
            .filter_map(|b| {
                if !self.matches_app(&b.target, &b.app) {
                    return None;
                }
                Some((Trigger::parse(&b.trigger).ok()?, b.trigger.clone()))
            })
            .collect()
    }
    pub fn route(&mut self, cfg: &Config) {
        self.routes.clear();
        for (i, b) in cfg.bindings.iter().enumerate() {
            if let Ok(t) = Trigger::parse(&b.trigger) {
                self.routes
                    .entry(t)
                    .or_default()
                    .insert(b.app.to_ascii_lowercase(), i);
            }
        }
    }
    pub fn listens(&self, t: Trigger) -> bool {
        self.routes.contains_key(&t)
    }
    pub fn resolve(&self, cfg: &Config, t: Trigger, app: &str) -> Option<(&Choice, String)> {
        let by_app = self.routes.get(&t)?;
        let i = by_app
            .get(&app.to_ascii_lowercase())
            .or_else(|| by_app.get(""))?;
        let b = cfg.bindings.get(*i)?;
        if !self.matches_app(&b.target, app) || !self.matches_app(&b.target, &b.app) {
            return None;
        }
        let c = self.get(&b.target)?;
        c.plan.as_ref()?;
        Some((c, b.param.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canceled_basic_plan_never_reaches_desktop() {
        let action = Action {
            uid: String::new(),
            name: "测试".into(),
            alias: String::new(),
            app: String::new(),
            kind: Kind::Text,
            value: String::new(),
        };
        let opts = Options::default();
        opts.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let result = Plan::Basic(action).run(String::new(), Target::default(), 0, opts, None);
        assert_eq!(result.unwrap_err(), "动作已取消");
    }
}
