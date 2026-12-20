use crate::{
    Error, Event, Host, Options, Program, Report, Result, Trace, Value, Values,
    expr::Expr,
    model::{Scope, Step},
    steps,
    value::*,
};
#[cfg(target_arch = "wasm32")]
use browser_clock::{Instant, sleep};
use std::{
    collections::HashMap,
    sync::{Mutex, atomic::Ordering},
    time::Duration,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{thread::sleep, time::Instant};

// 浏览器提供单调时钟。预览宿主可推进虚拟时间，避免阻塞工作线程。
#[cfg(target_arch = "wasm32")]
mod browser_clock {
    use std::time::Duration;
    unsafe extern "C" {
        fn now_ms() -> f64;
        fn wait_ms(ms: f64);
    }
    pub struct Instant(f64);
    impl Instant {
        pub fn now() -> Self {
            // SAFETY: 仅传递标量，宿主返回从页面启动算起的毫秒数。
            Self(unsafe { now_ms() })
        }
        pub fn elapsed(&self) -> Duration {
            Duration::from_secs_f64((Self::now().0 - self.0).max(0.0) / 1000.0)
        }
    }
    pub fn sleep(delay: Duration) {
        // SAFETY: 宿主只消费已验证的非负毫秒数。
        unsafe { wait_ms(delay.as_secs_f64() * 1000.0) }
    }
}

#[derive(Default)]
pub struct Engine {
    actions: HashMap<String, Program>,
    library: HashMap<String, Program>,
    running: Mutex<HashMap<String, usize>>,
    state: Mutex<HashMap<(String, String), Value>>,
    store: Option<std::sync::Arc<dyn crate::StateStore>>,
}

fn resolve<'a>(map: &'a HashMap<String, Program>, key: &str) -> Result<&'a Program> {
    if let Some(p) = map.get(&key.to_ascii_lowercase()) {
        return Ok(p);
    }
    let mut matches = map.values().filter(|a| a.name.eq_ignore_ascii_case(key));
    let p = matches
        .next()
        .ok_or_else(|| Error::step(format!("找不到动作或子程序 {key}")))?;
    if matches.next().is_some() {
        return Err(Error::step(format!("名称不唯一 {key}")));
    }
    Ok(p)
}

impl Engine {
    /// 没有读取或保存状态的动作不会访问持久层。
    pub fn set_state_store(&mut self, store: std::sync::Arc<dyn crate::StateStore>) {
        self.store = Some(store);
    }
    pub fn new() -> Self {
        Self::default()
    }
    pub fn register(&mut self, id: &str, mut program: Program) -> Result<()> {
        insert(&self.actions, id, &mut program)?;
        self.actions.insert(id.to_ascii_lowercase(), program);
        Ok(())
    }
    pub fn register_library(&mut self, id: &str, mut program: Program) -> Result<()> {
        insert(&self.library, id, &mut program)?;
        self.library.insert(id.to_ascii_lowercase(), program);
        Ok(())
    }

    /// 对可达的静态依赖预检，供桌面在执行任何操作前判断动作是否可用。
    pub fn check(&self, id: &str, allow_files: bool) -> Result<()> {
        let action = resolve(&self.actions, id)?;
        if action.root.steps.is_empty() {
            return Err(Error::invalid("动作没有可执行步骤"));
        }
        let mut visited = std::collections::HashSet::new();
        self.check_scope(&action.root, &action.root, allow_files, &mut visited)
    }

    fn check_scope(
        &self,
        root: &Scope,
        scope: &Scope,
        files: bool,
        visited: &mut std::collections::HashSet<*const Scope>,
    ) -> Result<()> {
        if visited.len() > 256 {
            return Err(Error::new("LIMIT", "静态依赖过多"));
        }
        if !visited.insert(scope) {
            return Ok(());
        }
        let mut blocks = vec![scope.steps.as_slice()];
        while let Some(block) = blocks.pop() {
            for step in block {
                let mut check = || -> Result<()> {
                    for expr in step.args.values() {
                        if let Expr::Var(key) = expr
                            && !declared(scope, key, false)
                        {
                            return Err(Error::invalid(format!("未声明的变量 {key}")));
                        }
                    }
                    for (_, key) in &step.outputs {
                        if !declared(scope, key, true) {
                            return Err(Error::invalid(format!("未声明的输出变量 {key}")));
                        }
                    }
                    match step.op.as_str() {
                        "subprogram" => {
                            let Some(Expr::Const(Value::String(key))) = step.args.get("subprogram")
                            else {
                                return Err(Error::step("无法静态解析子程序"));
                            };
                            let (next_root, child) = self.sub(root, scope, key)?;
                            validate_call(step, child)?;
                            self.check_scope(next_root, child, files, visited)
                        }
                        "runaction" => {
                            if matches!(step.args.get("type"),Some(Expr::Const(Value::String(s))) if s=="StartCurrentAction")
                            {
                                return Ok(());
                            }
                            let Some(Expr::Const(Value::String(key))) = step.args.get("actionid")
                            else {
                                return Err(Error::step("无法静态解析动作"));
                            };
                            let child = &resolve(&self.actions, key)?.root;
                            self.check_scope(child, child, files, visited)
                        }
                        "fileoperation" | "checkpathexists" | "readfile" | "writetextfile"
                        | "writeimagefile" | "zip" | "filesystemwatch" | "download"
                            if !files =>
                        {
                            Err(Error::new("PERMISSION", "未开放文件读取"))
                        }
                        _ => Ok(()),
                    }
                };
                check().map_err(|e| e.at(&scope.name, &step.path, &format!("sys:{}", step.op)))?;
                blocks.extend([step.yes.as_slice(), step.no.as_slice()]);
            }
        }
        Ok(())
    }

    fn sub<'a>(
        &'a self,
        root: &'a Scope,
        scope: &'a Scope,
        key: &str,
    ) -> Result<(&'a Scope, &'a Scope)> {
        if let Some(id) = key.strip_prefix("%%") {
            let sub = &resolve(&self.library, id)?.root;
            return Ok((sub, sub));
        }
        for subs in [&scope.subs, &root.subs] {
            if let Some(s) = subs
                .iter()
                .find(|s| s.id.eq_ignore_ascii_case(key))
                .or_else(|| subs.iter().find(|s| s.name.eq_ignore_ascii_case(key)))
            {
                return Ok((root, s));
            }
        }
        Err(Error::step(format!("找不到子程序 {key}")))
    }

    pub fn run(&self, id: &str, options: &Options, host: &mut dyn Host) -> Result<Report> {
        let program = resolve(&self.actions, id)?;
        if options.max_depth == 0 || options.max_steps == 0 || options.timeout.is_zero() {
            return Err(Error::new("INVALID_INPUT", "运行限额必须为正数"));
        }
        let mut run = Run {
            engine: self,
            options,
            host,
            start: Instant::now(),
            work: 0,
            remaining_bytes: 64 * 1024 * 1024,
            stack: 0,
            steps: 0,
            events: vec![],
            warnings: vec![],
            trace: vec![],
            changes: HashMap::new(),
            base: None,
        };
        let (frame, value) = run.invoke(program, &options.inputs, options.param.clone(), 1)?;
        run.check()?;
        let outputs = frame.outputs();
        if !run.changes.is_empty() {
            if let Some(store) = &self.store {
                run.load_state()?;
                store.commit(run.base.as_ref().expect("已加载状态"), &run.changes)?;
            } else {
                self.state.lock().unwrap().extend(run.changes);
            }
        }
        Ok(Report {
            return_value: value,
            variables: frame.vars,
            outputs,
            steps: run.steps,
            events: run.events,
            warnings: run.warnings,
            trace: run.trace,
        })
    }
}

fn declared(scope: &Scope, key: &str, write: bool) -> bool {
    (!write && key == "quicker_in_param")
        || key.eq_ignore_ascii_case("[cliptext]")
        || scope.vars.contains_key(key)
        || key
            .split_once('.')
            .is_some_and(|(parent, _)| scope.vars.contains_key(parent))
}

fn validate_call(step: &Step, child: &Scope) -> Result<()> {
    for key in step.args.keys() {
        if matches!(
            key.as_str(),
            "subprogram" | "summary" | "skipdebugoutput" | "stopiffail"
        ) {
            continue;
        }
        let name = key.strip_prefix("var:").unwrap_or(key);
        if !child
            .vars
            .iter()
            .any(|(k, v)| v.input && k.to_lowercase() == name)
        {
            return Err(Error::step(format!("子程序未声明输入 {key}")));
        }
    }
    for (key, _) in &step.outputs {
        if matches!(key.as_str(), "issuccess" | "errormessage") {
            continue;
        }
        let name = key.strip_prefix("var:").unwrap_or(key);
        if !child
            .vars
            .iter()
            .any(|(k, v)| v.output && k.to_lowercase() == name)
        {
            return Err(Error::step(format!("子程序未声明输出 {key}")));
        }
    }
    Ok(())
}

fn insert(map: &HashMap<String, Program>, id: &str, p: &mut Program) -> Result<()> {
    if id.is_empty() || map.contains_key(&id.to_ascii_lowercase()) {
        return Err(Error::invalid(format!("ID 为空或重复 {id}")));
    }
    p.id = id.to_owned();
    Ok(())
}

struct Frame<'a> {
    root: &'a Scope,
    scope: &'a Scope,
    action: &'a Program,
    vars: Values,
    param: String,
}
impl<'a> Frame<'a> {
    fn new(
        root: &'a Scope,
        scope: &'a Scope,
        action: &'a Program,
        inputs: &Values,
        param: String,
    ) -> Result<Self> {
        let mut vars = Values::new();
        for key in inputs.keys() {
            if !scope.vars.get(key).is_some_and(|v| v.input) {
                return Err(Error::new(
                    "INVALID_INPUT",
                    format!("未声明的输入参数 {key}"),
                ));
            }
        }
        for (key, def) in &scope.vars {
            let value = match inputs.get(key) {
                Some(v) => convert(&def.kind, v.clone())?,
                None => def.initial.clone(),
            };
            vars.insert(key.clone(), value);
        }
        Ok(Self {
            root,
            scope,
            action,
            vars,
            param,
        })
    }
    fn outputs(&self) -> Values {
        self.vars
            .iter()
            .filter(|(k, _)| self.scope.vars[*k].output)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
    fn eval(&self, expr: &Expr, host: &mut dyn Host) -> Result<Value> {
        expr.eval(&mut |key| {
            if key.eq_ignore_ascii_case("[cliptext]") {
                host.clipboard().map(Value::String)
            } else {
                read(&self.vars, &self.param, key)
            }
        })
    }
    fn write(&mut self, name: &str, v: Value) -> Result<()> {
        if let Some(var) = self.scope.vars.get(name) {
            self.vars.insert(name.into(), convert(&var.kind, v)?);
        } else if let Some((parent, key)) = name.split_once('.')
            && let Some(Value::Object(map)) = self.vars.get_mut(parent)
        {
            map.insert(key.into(), v);
        } else {
            return Err(Error::step(format!("未声明的输出变量 {name}")));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct Params(pub Values);
impl Params {
    pub fn val(&self, k: &str) -> Value {
        self.0.get(k).cloned().unwrap_or_default()
    }
    pub fn s(&self, k: &str, default: &str) -> String {
        self.0.get(k).map(text).unwrap_or_else(|| default.into())
    }
    pub fn b(&self, k: &str, default: bool) -> Result<bool> {
        self.0.get(k).map(boolean).unwrap_or(Ok(default))
    }
    pub fn i(&self, k: &str, default: i64) -> Result<i64> {
        self.0.get(k).map(int).unwrap_or(Ok(default))
    }
}

enum Flow {
    Next,
    Break,
    Continue,
    Return(Value),
    Force(Value),
}

pub(crate) struct Run<'a> {
    engine: &'a Engine,
    options: &'a Options,
    pub host: &'a mut dyn Host,
    start: Instant,
    work: usize,
    remaining_bytes: usize,
    stack: usize,
    steps: usize,
    events: Vec<Event>,
    warnings: Vec<Error>,
    trace: Vec<Trace>,
    changes: HashMap<(String, String), Value>,
    base: Option<crate::StateSnapshot>,
}

impl<'a> Run<'a> {
    pub fn check(&self) -> Result<()> {
        if self.options.cancel.load(Ordering::Relaxed) {
            return Err(Error::new("CANCELLED", "动作已取消"));
        }
        if self.start.elapsed() >= self.options.timeout {
            return Err(Error::new("TIMEOUT", "动作运行超时"));
        }
        Ok(())
    }
    fn tick(&mut self) -> Result<()> {
        self.work += 1;
        if self.work > self.options.max_steps {
            return Err(Error::new("LIMIT", "超过步骤与迭代次数上限"));
        }
        self.check()
    }
    pub(crate) fn wait(&self, ms: i64) -> Result<()> {
        if ms < 0 {
            return Err(Error::step("等待时间不能为负数"));
        }
        if ms == 0 {
            return self.check();
        }
        let start = Instant::now();
        let delay = Duration::from_millis(ms as u64);
        while let Some(left) = delay.checked_sub(start.elapsed()) {
            self.check()?;
            sleep(left.min(Duration::from_millis(10)));
        }
        self.check()
    }
    pub fn emit(&mut self, event: Event) -> Result<()> {
        self.check()?;
        let bytes = match &event {
            Event::Clipboard { text } | Event::Text { text, .. } => text.len(),
            Event::Notify { title, message, .. } => title.len() + message.len(),
            Event::Log { message } => message.len(),
            Event::OpenUrl { url } => url.len(),
            Event::SendKeys { keys } => keys.len(),
        };
        self.charge(bytes)?;
        self.host.emit(&event)?;
        self.events.push(event);
        Ok(())
    }
    fn depth(&self, d: usize) -> Result<()> {
        if d > self.options.max_depth.min(64) {
            return Err(Error::new("LIMIT", "超过调用深度上限"));
        }
        Ok(())
    }
    fn load_state(&mut self) -> Result<()> {
        if let Some(store) = &self.engine.store
            && self.base.is_none()
        {
            self.base = Some(store.load()?);
        }
        Ok(())
    }
    fn saved(&mut self, key: &(String, String)) -> Result<Option<Value>> {
        self.load_state()?;
        Ok(self.changes.get(key).cloned().or_else(|| match &self.base {
            Some(s) => s.values.get(key).cloned(),
            None => self.engine.state.lock().unwrap().get(key).cloned(),
        }))
    }

    fn invoke(
        &mut self,
        action: &'a Program,
        inputs: &Values,
        param: String,
        depth: usize,
    ) -> Result<(Frame<'a>, Value)> {
        self.depth(depth)?;
        self.check()?;
        let mut frame = Frame::new(&action.root, &action.root, action, inputs, param)?;
        for (key, def) in &action.root.vars {
            if def.save {
                self.load_state()?;
            }
            if def.save
                && !inputs.contains_key(key)
                && let Some(value) = self.saved(&(action.id.clone(), format!("var:{key}")))?
            {
                frame.write(key, value)?;
            }
        }
        {
            let mut running = self.engine.running.lock().unwrap();
            let n = running.entry(action.id.clone()).or_default();
            if action.single && *n > 0 {
                return Err(Error::new("ALREADY_RUNNING", "动作已在运行"));
            }
            *n += 1;
        }
        let before = self.changes.clone();
        let result = self.block(&action.root.steps, &mut frame, depth, false);
        *self
            .engine
            .running
            .lock()
            .unwrap()
            .get_mut(&action.id)
            .unwrap() -= 1;
        let value = match result {
            Err(e) => {
                self.changes = before;
                return Err(e);
            }
            Ok(Flow::Return(v) | Flow::Force(v)) => v,
            _ => Value::Null,
        };
        for (key, def) in &action.root.vars {
            if def.save {
                self.changes.insert(
                    (action.id.clone(), format!("var:{key}")),
                    frame.vars[key].clone(),
                );
            }
        }
        Ok((frame, value))
    }

    fn charge(&mut self, bytes: usize) -> Result<()> {
        self.remaining_bytes = self
            .remaining_bytes
            .checked_sub(bytes)
            .ok_or_else(|| Error::new("LIMIT", "超过累计数据写入上限"))?;
        Ok(())
    }
    fn publish(&mut self, frame: &mut Frame, step: &Step, k: &str, v: Value) -> Result<()> {
        for (key, name) in &step.outputs {
            if key.eq_ignore_ascii_case(k) {
                self.charge(crate::value::size(&v))?;
                if name.eq_ignore_ascii_case("[cliptext]") {
                    self.emit(Event::Clipboard { text: text(&v) })?;
                } else {
                    frame.write(name, v.clone())?;
                }
            }
        }
        Ok(())
    }

    fn block(
        &mut self,
        steps: &[Step],
        frame: &mut Frame<'a>,
        depth: usize,
        in_loop: bool,
    ) -> Result<Flow> {
        if self.stack >= 64 {
            return Err(Error::new("LIMIT", "步骤组和调用嵌套过深"));
        }
        self.stack += 1;
        let flow = self.execute_block(steps, frame, depth, in_loop);
        self.stack -= 1;
        flow
    }
    fn execute_block(
        &mut self,
        steps: &[Step],
        frame: &mut Frame<'a>,
        depth: usize,
        in_loop: bool,
    ) -> Result<Flow> {
        for step in steps {
            let location =
                |e: Error| e.at(&frame.scope.name, &step.path, &format!("sys:{}", step.op));
            self.tick().map_err(location)?;
            self.steps += 1;
            let index = self.trace.len();
            if self.options.trace {
                self.trace.push(Trace {
                    step: self.steps,
                    depth,
                    scope: frame.scope.name.clone(),
                    path: step.path.clone(),
                    runner: format!("sys:{}", step.op),
                });
            }
            let mut p = Params::default();
            let result = (|| {
                for flag in ["stopiffail", "skiperr"] {
                    if let Some(expr) = step.args.get(flag) {
                        p.0.insert(flag.into(), frame.eval(expr, self.host)?);
                    }
                }
                for (k, expr) in &step.args {
                    if !matches!(k.as_str(), "stopcondition" | "stopiffail" | "skiperr") {
                        p.0.insert(k.clone(), frame.eval(expr, self.host)?);
                    }
                }
                self.dispatch(step, frame, &p, depth, in_loop)
            })();
            if self.options.trace {
                self.host
                    .after_step(&self.trace[index], &p.0, &frame.vars, result.as_ref().err());
            }
            match result {
                Ok(Flow::Next) => {}
                Ok(flow) => return Ok(flow),
                Err(e) => {
                    let error = e.at(&frame.scope.name, &step.path, &format!("sys:{}", step.op));
                    let skip = if step.op == "group" {
                        p.b("skiperr", false)?
                    } else {
                        !p.b("stopiffail", true)?
                    };
                    if !skip
                        || !matches!(
                            error.code,
                            "STEP_FAILED" | "ACTION_FAILED" | "ALREADY_RUNNING" | "IO"
                        )
                    {
                        return Err(error);
                    }
                    self.publish(frame, step, "isSuccess", false.into())?;
                    self.publish(frame, step, "errorMessage", error.message.clone().into())?;
                    self.warnings.push(error);
                }
            }
            self.wait(step.delay as i64)
                .map_err(|e| e.at(&frame.scope.name, &step.path, &format!("sys:{}", step.op)))?;
        }
        Ok(Flow::Next)
    }

    fn dispatch(
        &mut self,
        step: &Step,
        frame: &mut Frame<'a>,
        p: &Params,
        depth: usize,
        in_loop: bool,
    ) -> Result<Flow> {
        let mut result = Values::new();
        match step.op.as_str() {
            "comment" => {}
            "jsscript" => {
                if p.b("allclr", false)? {
                    return Err(Error::new("PERMISSION", "不支持脚本调用 CLR"));
                }
                #[cfg(target_arch = "wasm32")]
                return Err(Error::new(
                    "PERMISSION",
                    "JavaScript 步骤需要本地执行器授权",
                ));
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.host.desktop("jsscript", &Values::new())?;
                    self.check()?;
                    let outcome = crate::script::execute(
                        &p.s("script", ""),
                        &frame.vars,
                        &frame.param,
                        self.options,
                        self.start,
                    )?;
                    if outcome.code != 0 {
                        self.publish(frame, step, "return", outcome.code.into())?;
                        return Err(Error::step(format!(
                            "JavaScript 返回错误代码 {}",
                            outcome.code
                        )));
                    }
                    let mut changes = Values::new();
                    for (name, mut v) in outcome.changes {
                        let def = frame
                            .scope
                            .vars
                            .get(&name)
                            .ok_or_else(|| Error::step("脚本无法新建未声明的变量"))?;
                        if matches!(def.kind.as_str(), "4" | "list")
                            && let Some(a) = v.as_array_mut()
                        {
                            for x in a {
                                *x = text(x).into()
                            }
                        }
                        let v = convert(&def.kind, v)?;
                        self.charge(size(&v))?;
                        changes.insert(name, v);
                    }
                    for event in outcome.events {
                        self.emit(event)?
                    }
                    self.check()?;
                    frame.vars.extend(changes);
                    result.insert("return".into(), 0.into());
                }
            }
            "form" | "managelist" | "showtext" => {
                let mut input = p.0.clone();
                input.insert("_actionid".into(), frame.action.id.clone().into());
                let by_vars = step.op == "form" && p.s("operation", "variables") == "variables";
                if by_vars {
                    input.insert("dictvar".into(), Value::Object(frame.vars.clone()));
                }
                result = self.host.desktop(&step.op, &input)?;
                let field = if step.op == "managelist" {
                    "list"
                } else {
                    "dictVar"
                };
                if let Some(value) = result.get(field) {
                    self.charge(size(value))?;
                    if by_vars {
                        for (name, v) in value
                            .as_object()
                            .ok_or_else(|| Error::step("表单结果需要词典"))?
                        {
                            frame.write(name, v.clone())?;
                        }
                    } else if let Some(Expr::Var(name)) = step.args.get(&field.to_ascii_lowercase())
                    {
                        if field == "dictVar" {
                            let mut merged =
                                p.val("dictvar").as_object().cloned().unwrap_or_default();
                            merged.extend(
                                value
                                    .as_object()
                                    .ok_or_else(|| Error::step("表单结果需要词典"))?
                                    .clone(),
                            );
                            frame.write(name, Value::Object(merged))?;
                        } else {
                            frame.write(name, value.clone())?;
                        }
                    }
                }
            }
            "delay" => self.wait(p.i("delayms", 0)?)?,
            "stop" => {
                let value = p.val("return");
                let msg = p.s("showmessage", "");
                if !msg.is_empty() {
                    self.emit(Event::Notify {
                        title: String::new(),
                        message: msg.clone(),
                        level: if p.b("iserror", false)? {
                            "Error"
                        } else {
                            "Info"
                        }
                        .into(),
                    })?;
                }
                if p.b("iserror", false)? {
                    return Err(Error::new(
                        "ACTION_FAILED",
                        if value.is_null() { msg } else { text(&value) },
                    ));
                }
                return Ok(if p.s("method", "") == "forcestop" {
                    Flow::Force(value)
                } else {
                    Flow::Return(value)
                });
            }
            "break" if in_loop => return Ok(Flow::Break),
            "continue" if in_loop => return Ok(Flow::Continue),
            "break" | "continue" => return Err(Error::step("循环外不能跳出或继续")),
            "if" | "simpleif" | "group" => {
                if p.b("usemultithread", false)? {
                    return Err(Error::step("不支持并行分组"));
                }
                let body = if step.op == "group" || p.b("condition", false)? {
                    &step.yes
                } else {
                    &step.no
                };
                let flow = self.block(body, frame, depth, in_loop)?;
                if !matches!(flow, Flow::Next) {
                    return Ok(flow);
                }
            }
            "repeat" | "each" => {
                if p.b("usemultithread", false)? {
                    return Err(Error::step("不支持并行循环"));
                }
                let each = step.op == "each";
                let items = if each { list(p.val("input"))? } else { vec![] };
                let count = if each {
                    items.len() as i64
                } else {
                    p.i("count", 1)?
                };
                let start = if each { 0 } else { p.i("startindex", 0)? };
                let delay = if each { 0 } else { p.i("repeatdelayms", 1)? };
                let mut i = 0;
                while i < count || count == -1 {
                    self.tick()?;
                    self.publish(frame, step, "count", (i + start).into())?;
                    if each {
                        self.publish(frame, step, "item", items[i as usize].clone())?;
                    }
                    if let Some(expr) = step.args.get("stopcondition")
                        && boolean(&frame.eval(expr, self.host)?)?
                    {
                        break;
                    }
                    match self.block(&step.yes, frame, depth, true)? {
                        Flow::Next | Flow::Continue => {}
                        Flow::Break => break,
                        flow => return Ok(flow),
                    }
                    i += 1;
                    if delay != 0 && (i < count || count == -1) {
                        self.wait(delay)?;
                    }
                }
            }
            "subprogram" => {
                self.depth(depth + 1)?;
                let (root, scope) =
                    self.engine
                        .sub(frame.root, frame.scope, &p.s("subprogram", ""))?;
                validate_call(step, scope)?;
                let mut args = Values::new();
                for (name, var) in &scope.vars {
                    let key = name.to_lowercase();
                    if var.input
                        && let Some(v) = p.0.get(&format!("var:{key}")).or_else(|| p.0.get(&key))
                    {
                        args.insert(name.clone(), v.clone());
                    }
                }
                let mut child = Frame::new(root, scope, frame.action, &args, frame.param.clone())?;
                if let flow @ Flow::Force(_) =
                    self.block(&scope.steps, &mut child, depth + 1, false)?
                {
                    return Ok(flow);
                }
                for (name, value) in child.outputs() {
                    result.insert(format!("var:{}", name.to_lowercase()), value.clone());
                    result.insert(name.to_lowercase(), value);
                }
            }
            "runaction" => {
                let method = p.s("type", "StartAction");
                let target = if method == "StartCurrentAction" {
                    frame.action
                } else {
                    resolve(&self.engine.actions, &p.s("actionid", ""))?
                };
                result.insert("actionTitle".into(), target.name.clone().into());
                if method == "GetRunningActionCount" {
                    result.insert(
                        "count".into(),
                        self.engine
                            .running
                            .lock()
                            .unwrap()
                            .get(&target.id)
                            .copied()
                            .unwrap_or_default()
                            .into(),
                    );
                } else if matches!(method.as_str(), "StartAction" | "StartCurrentAction")
                    && p.b("wait", true)?
                {
                    let (_, v) =
                        self.invoke(target, &Values::new(), p.s("inputparam", ""), depth + 1)?;
                    result.insert("output".into(), text(&v).into());
                } else {
                    return Err(Error::step("仅支持同步调用动作"));
                }
            }
            "statestorage" => {
                self.load_state()?;
                let op = p.s("type", "");
                let id = if op.contains("Global") {
                    String::new()
                } else {
                    frame.action.id.clone()
                };
                let key = (id, format!("state:{}", p.s("key", "")));
                match op.as_str() {
                    "saveActionState" | "saveGlobalState" => {
                        let v = p.val("value");
                        self.changes
                            .insert(key, if v == "*NULL*" { Value::Null } else { v });
                    }
                    "readActionState" | "readGlobalState" => {
                        let value = self.saved(&key)?.filter(|v| !v.is_null());
                        result.insert("isSuccess".into(), value.is_some().into());
                        let v = value.unwrap_or_else(|| p.val("defaultvalue"));
                        result.insert("isEmpty".into(), text(&v).is_empty().into());
                        result.insert("value".into(), v);
                    }
                    _ => return Err(Error::step("不支持的状态操作")),
                }
            }
            _ => {
                result = steps::execute(self, step, p, &frame.param)?;
                for name in ["list", "dict", "table"] {
                    if let Some(v) = result.remove(&format!("@{name}"))
                        && let Some(Expr::Var(dest)) = step.args.get(name)
                    {
                        frame.write(dest, v)?;
                    }
                }
            }
        }
        if !result.contains_key("isSuccess") {
            result.insert("isSuccess".into(), true.into());
        }
        for (k, v) in result {
            self.publish(frame, step, &k, v)?;
        }
        Ok(Flow::Next)
    }
}
