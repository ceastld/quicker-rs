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
    ) -> Result<usize, String> {
        match self {
            Self::Basic(a) => {
                if !param.is_empty() {
                    return Err("普通动作不接收组合动作参数".into());
                }
                if a.kind == Kind::Open && !desktop::confirm_open(&a) {
                    return Err("已取消打开目标".into());
                }
                target.run(a)?;
                Ok(1)
            }
            Self::Flow(engine, id) => {
                let opt = Options { param, ..options };
                let report =
                    flow::run_with(&engine, &id, target, owner, &opt).map_err(|e| e.to_string())?;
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
    pub list: Vec<Choice>,
    index: HashMap<String, usize>,
    routes: HashMap<Trigger, HashMap<String, usize>>,
}
impl Catalog {
    pub fn new(state: Option<&next::State>, cfg: &Config) -> Self {
        let mut engine = Engine::new();
        let p = Program::compile(include_str!("../../../assets/resident-demo.json"))
            .expect("内置动作格式");
        engine.register("ready", p).unwrap();
        let mut c = Self {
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
            flow::local_engine(path).map_err(|e| e.to_string())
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
    pub fn active(&self, cfg: &Config) -> Vec<(Trigger, String)> {
        cfg.bindings
            .iter()
            .filter_map(|b| {
                self.get(&b.target)?.plan.as_ref()?;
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
        let c = self.get(&b.target)?;
        c.plan.as_ref()?;
        Some((c, b.param.clone()))
    }
}
