#![windows_subsystem = "windows"]
mod bindings;
mod catalog;
mod gestures;
mod library;
mod surface;
mod ui;

use bindings::{Binding, Config, Registrations, Trigger};
use catalog::{Catalog, Plan};
use quicker_engine::Options;
use quicker_windows::bridge::View;
use quicker_windows::{
    account,
    desktop::{self, Target, wide},
    next,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Instant, SystemTime},
};
use ui::*;
use windows_sys::{
    Win32::{
        Foundation::*,
        System::Threading::CreateMutexW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

type Stamp = Option<(SystemTime, u64)>;
fn stamp(path: &Path) -> Stamp {
    let m = path.metadata().ok()?;
    Some((m.modified().ok()?, m.len()))
}
struct Work {
    plan: Plan,
    param: String,
    title: String,
    target: Target,
    options: Options,
}
enum Done {
    SignedOut(Result<String, String>),
    Ui(u32, Option<quicker_windows::bridge::Command>),
    Ran(Result<String, String>),
    Synced(Result<Option<next::State>, next::Failure>, Stamp),
}
fn post(tx: &mpsc::Sender<Done>, owner: isize, done: Done) {
    if tx.send(done).is_ok() {
        unsafe {
            PostMessageW(owner as _, READY, 0, 0);
        }
    }
}
fn worker(owner: isize, tx: mpsc::Sender<Done>, profile: Option<PathBuf>) -> mpsc::Sender<Work> {
    let (inbox, rx) = mpsc::channel::<Work>();
    thread::spawn(move || {
        while let Ok(work) = rx.recv() {
            let start = Instant::now();
            let result = work
                .plan
                .run(
                    work.param,
                    work.target,
                    owner,
                    work.options,
                    profile.as_deref(),
                )
                .map(|n| {
                    format!(
                        "已执行「{}」 · {n} 步 · {:.2} ms",
                        work.title,
                        start.elapsed().as_secs_f64() * 1000.
                    )
                })
                .map_err(|e| format!("「{}」 · {e}", work.title));
            post(&tx, owner, Done::Ran(result));
        }
    });
    inbox
}

struct App {
    surface: surface::Surface,
    ui: Ui,
    dir: PathBuf,
    state: Option<next::State>,
    stamp: Stamp,
    catalog: Catalog,
    cfg: Config,
    // 自动选用备用快捷键时，内存中的有效配置和磁盘默认值可能不同。
    source: Option<Vec<Binding>>,
    filtered: Vec<usize>,
    edit: Option<usize>,
    paused: bool,
    syncing: bool,
    invalid_config: bool,
    in_flight: Option<Arc<AtomicBool>>,
    reg: Registrations,
    sender: mpsc::Sender<Work>,
    tx: mpsc::Sender<Done>,
    rx: mpsc::Receiver<Done>,
}

impl App {
    fn new(ui: Ui, dir: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let cfg = Config {
            bindings: Vec::new(),
        };
        let mut app = Self {
            surface: surface::Surface::default(),
            ui,
            dir: dir.clone(),
            state: None,
            stamp: None,
            catalog: Catalog::new(None, &cfg),
            source: None,
            cfg,
            filtered: vec![],
            edit: None,
            paused: false,
            syncing: false,
            invalid_config: false,
            in_flight: None,
            reg: Registrations::new(ui.0),
            sender: worker(ui.0 as isize, tx.clone(), Some(dir)),
            tx,
            rx,
        };
        app.reload();
        app
    }
    fn cache(&self) -> PathBuf {
        self.dir.join("next.bin")
    }
    fn path(&self) -> PathBuf {
        self.dir.join("triggers.json")
    }
    fn reload(&mut self) {
        let cfg = Config::load(&self.path());
        self.invalid_config = cfg.is_err();
        if let Ok(config) = &cfg {
            self.source = self.path().exists().then(|| config.bindings.clone());
            self.cfg = config.clone()
        }
        let key = stamp(&self.cache());
        if self.state.is_none() || key != self.stamp {
            self.stamp = key;
            match next::load(&self.cache()) {
                Ok(s) => self.state = s.map(|v| next::State::with_profile(v, Some(&self.dir))),
                Err(e) => {
                    self.state = None;
                    self.rebuild();
                    self.ui.error(&e);
                    return;
                }
            }
        }
        self.rebuild();
        if let Err(e) = cfg {
            self.ui.error(&format!("保留上次的绑定 · {e}"))
        }
    }
    fn apply(&mut self) -> Result<(), String> {
        let wanted = if self.paused {
            vec![]
        } else {
            self.catalog.active(&self.cfg)
        };
        self.reg.apply(&wanted)
    }
    fn rebuild(&mut self) {
        self.catalog = Catalog::with_profile(self.state.as_ref(), &self.cfg, Some(&self.dir));
        let mut result = self.apply();
        if result.is_err() && !self.invalid_config && self.source.is_none() && !self.paused {
            result = Config::available_defaults(|cfg| self.reg.apply(&self.catalog.active(cfg)))
                .map(|cfg| {
                    self.cfg = cfg;
                    self.catalog.route(&self.cfg);
                    if let Some(panel) = self
                        .cfg
                        .bindings
                        .iter()
                        .find(|b| b.target == bindings::PANEL)
                    {
                        self.ui.balloon(&format!(
                            "部分默认键已被占用。使用 {} 打开快捷面板。",
                            panel.trigger
                        ));
                    } else {
                        self.ui
                            .balloon("默认面板快捷键已被占用。请从托盘管理页选择其他组合。");
                    }
                });
        }
        if result.is_err() {
            self.paused = true;
            let _ = self.apply();
        }
        self.edit = None;
        self.render();
        if let Err(e) = result {
            self.ui.error(&format!("已暂停 · {e}"))
        } else if self.state.is_none() {
            self.ui
                .status("点击「登录 Next」拉取动作，或点「导入」选择本地 JSON。")
        } else {
            let count = self
                .catalog
                .list
                .iter()
                .filter(|c| c.key.starts_with("next:") && c.plan.is_some())
                .count();
            self.ui.status(&format!("已预编译 · {count} 个 Next 动作已通过静态检查。选择动作，填写触发方式，点「保存绑定」。"))
        }
        self.refresh_panel();
    }
    fn selected(&self) -> Option<usize> {
        self.filtered.get(self.ui.index(406)?).copied()
    }
    fn detail(&self) {
        self.ui.set(
            408,
            self.selected()
                .map(|i| self.catalog.list[i].detail.as_str())
                .unwrap_or("未选中动作"),
        );
    }
    fn filter(&mut self, desired: Option<usize>) {
        let q = self.ui.text(404).trim().to_lowercase();
        self.filtered = self
            .catalog
            .list
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                q.is_empty()
                    || c.title.to_lowercase().contains(&q)
                    || c.key.to_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();
        self.ui.list(
            406,
            self.filtered.iter().map(|&i| {
                let c = &self.catalog.list[i];
                let prefix = if c.plan.is_none() {
                    "[未支持] "
                } else if c.key.starts_with("next:") {
                    "[Next] "
                } else if c.key.starts_with("file:") {
                    "[本地] "
                } else {
                    "[内置] "
                };
                format!("{prefix}{}", c.title)
            }),
        );
        self.ui.select(
            406,
            desired
                .and_then(|i| self.filtered.iter().position(|&x| x == i))
                .or(Some(0)),
        );
        self.detail();
    }
    fn render(&mut self) {
        let current = self.selected();
        let summary = self
            .state
            .as_ref()
            .map_or_else(|| "尚未登录 Next".to_owned(), |s| s.snapshot.summary());
        let status = if self.paused {
            "已暂停"
        } else {
            "监听中"
        };
        self.ui.set(401, &format!("{status} · {summary}"));
        self.ui.set(
            415,
            if self.paused {
                "恢复触发"
            } else {
                "暂停触发"
            },
        );
        self.ui.tray(NIM_MODIFY, self.paused);
        self.ui.list(
            407,
            self.cfg.bindings.iter().map(|b| {
                let name = self
                    .catalog
                    .get(&b.target)
                    .filter(|c| c.plan.is_some())
                    .map_or("未加载或不支持", |c| c.title.as_str());
                let app = if b.app.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", b.app)
                };
                format!("{}{app} · {name}", b.trigger)
            }),
        );
        self.ui.select(407, self.edit);
        self.filter(current);
    }
    fn select_binding(&mut self) {
        let Some(i) = self.ui.index(407) else { return };
        let Some(b) = self.cfg.bindings.get(i) else {
            return;
        };
        self.edit = Some(i);
        self.ui.set(409, &b.trigger);
        self.ui.set(410, &b.app);
        self.ui.set(411, &b.param);
        self.ui.set(404, "");
        let found = self.catalog.list.iter().position(|c| c.key == b.target);
        self.filter(found);
        if found.is_none() {
            self.ui.select(406, None);
            self.ui.set(
                408,
                "此绑定的动作不可用，请重新登录对应账号或选择其他动作。",
            )
        }
        self.ui
            .status("正在编辑右侧选中的绑定。要保留它并另加一个触发方式，请先点「新绑定」。");
    }
    fn save(&mut self, remove: bool) -> Result<(), String> {
        let mut cfg = self.cfg.clone();
        if remove {
            let i = self.edit.ok_or("请先从右侧选择绑定")?;
            cfg.bindings.remove(i);
        } else {
            let choice = &self.catalog.list[self.selected().ok_or("请先选择动作")?];
            if choice.plan.is_none() {
                return Err(format!("无法绑定 · {}", choice.detail));
            }
            let b = Binding {
                trigger: self.ui.text(409).trim().into(),
                target: choice.key.clone(),
                app: self.ui.text(410).trim().into(),
                param: self.ui.text(411),
            };
            let t = Trigger::parse(&b.trigger)?;
            if !b.param.is_empty() && matches!(choice.plan, Some(Plan::Basic(_))) {
                return Err("普通动作无需参数，请清空动作参数".into());
            }
            if let Some(i) = cfg.matching(t, &b.app)
                && Some(i) != self.edit
            {
                return Err("该组合已绑定，请从右侧选中它后更新".into());
            }
            match self.edit {
                Some(i) => cfg.bindings[i] = b,
                None => cfg.bindings.push(b),
            }
        }
        self.persist(cfg)
    }
    fn persist(&mut self, cfg: Config) -> Result<(), String> {
        if self.invalid_config {
            return Err("触发配置格式无效，修复并重载后再保存".into());
        }
        let path = self.path();
        let current = if path.try_exists().map_err(|e| e.to_string())? {
            Some(Config::load(&path)?.bindings)
        } else {
            None
        };
        if current != self.source {
            return Err("配置已在外部修改，请先重载".into());
        }
        cfg.validate()?;
        if !self.paused {
            self.reg.apply(&self.catalog.active(&cfg))?
        }
        if let Err(e) = cfg.save(&self.path()) {
            if self.apply().is_err() {
                self.set_paused(true)?
            }
            return Err(e);
        }
        self.source = Some(cfg.bindings.clone());
        self.cfg = cfg;
        self.catalog.route(&self.cfg);
        self.edit = None;
        self.render();
        self.ui.status(if self.paused {
            "绑定已保存，当前已暂停。"
        } else {
            "绑定已保存并生效。关闭窗口后执行器仍在系统托盘运行。"
        });
        Ok(())
    }
    fn set_paused(&mut self, on: bool) -> Result<(), String> {
        self.paused = on;
        if let Err(e) = self.apply() {
            self.paused = true;
            return Err(e);
        }
        if on {
            self.cancel()
        }
        self.render();
        self.ui.status(if on {
            "已暂停并释放全部快捷键与鼠标监听"
        } else {
            "已恢复触发"
        });
        Ok(())
    }
    fn cancel(&self) {
        if let Some(token) = &self.in_flight {
            token.store(true, Ordering::Relaxed)
        }
    }
    fn fire(&mut self, t: Trigger) {
        if self.paused || self.is_picking() || self.in_flight.is_some() || !self.catalog.listens(t)
        {
            return;
        }
        let target = Target::current();
        // 在输入快捷键时，即使该组合已被注册，也不要在管理窗口上执行原动作。
        if self.surface_is_visible() && target.app.eq_ignore_ascii_case("quicker-ui.exe") {
            return;
        }
        let Some((choice, param)) = self.catalog.resolve(&self.cfg, t, &target.app) else {
            return;
        };
        let Some(plan) = choice.plan.clone() else {
            return;
        };
        self.start_action(
            plan,
            choice.key.clone(),
            choice.title.clone(),
            param,
            target,
        );
    }
    fn start_action(
        &mut self,
        plan: Plan,
        key: String,
        title: String,
        param: String,
        target: Target,
    ) {
        if matches!(plan, Plan::Panel) {
            self.panel(target);
            return;
        }
        let options = Options::default();
        self.in_flight = Some(options.cancel.clone());
        if self
            .sender
            .send(Work {
                plan,
                param,
                title,
                target,
                options,
            })
            .is_err()
        {
            self.in_flight = None;
            self.ui.error("执行线程已退出，请重启执行器");
        } else {
            self.surface.running_key = Some(key);
        }
    }
    fn account(&mut self, refresh: bool) -> Result<(), String> {
        if self.syncing {
            return Err("正在同步，请稍候".into());
        }
        let prior = self.state.as_ref().map(|s| s.snapshot.clone());
        let req = account::open(self.ui.0 as _, prior.as_deref(), refresh)?;
        if matches!(req, next::Request::Cancel) {
            return Ok(());
        }
        self.syncing = true;
        self.ui.status("正在连接工作台并拉取动作…");
        let path = self.cache();
        let tx = self.tx.clone();
        let hwnd = self.ui.0 as isize;
        thread::spawn(move || {
            let result = match req {
                next::Request::Pull(login) => next::pull(&path, login, prior.as_deref(), |_, _| {})
                    .map(|s| Some(next::State::with_profile(s, path.parent()))),
                next::Request::Clear => {
                    post(
                        &tx,
                        hwnd,
                        Done::SignedOut(next::forget(&path, prior.as_deref())),
                    );
                    return;
                }
                next::Request::Cancel => unreachable!(),
            };
            post(&tx, hwnd, Done::Synced(result, stamp(&path)));
        });
        Ok(())
    }
    fn completed(&mut self) {
        while let Ok(done) = self.rx.try_recv() {
            match done {
                Done::SignedOut(result) => {
                    self.syncing = false;
                    self.cancel();
                    self.stamp = stamp(&self.cache());
                    self.state = None;
                    self.rebuild();
                    match result {
                        Ok(message) => self.ui.status(&message),
                        Err(e) => self
                            .ui
                            .error(&format!("已停止使用账号，本机缓存清理失败 · {e}")),
                    }
                }
                Done::Ui(id, command) => {
                    if let Err(e) = self.handle_ui(id, command) {
                        self.ui.status(&e);
                        self.refresh_ui(View::Error);
                        if !self.surface_is_visible() {
                            self.ui.balloon(&e);
                        }
                    }
                    continue;
                }
                Done::Ran(res) => {
                    let success = res.is_ok();
                    match res {
                        Ok(s) => self.ui.status(&s),
                        Err(e) => self.ui.error(&e),
                    }
                    self.finish_action(success);
                }
                Done::Synced(res, stamp) => {
                    self.syncing = false;
                    match res {
                        Ok(s) => {
                            self.cancel();
                            self.stamp = stamp;
                            self.state = s;
                            self.rebuild();
                        }
                        Err(next::Failure::Expired) => {
                            if let Some(s) = self
                                .state
                                .as_mut()
                                .and_then(|s| Arc::get_mut(&mut s.snapshot))
                            {
                                s.expire()
                            }
                            self.ui
                                .error("登录已过期，请重新登录。已缓存的动作仍可离线使用。");
                        }
                        Err(next::Failure::Other(e)) => self.ui.error(&e),
                    }
                }
            }
            self.refresh_ui(View::Refresh);
        }
    }
    fn import_file(&mut self, path: Option<String>) -> View {
        let Some(path) = path else {
            return View::Refresh;
        };
        let i = self.catalog.file(&path);
        self.ui.set(404, "");
        self.filter(Some(i));
        View::Imported
    }
    fn external_command(&mut self, w: usize) {
        let result = self.command(w);
        if let Err(error) = result {
            self.ui.error(&error);
            self.refresh_ui(View::Error);
        } else if matches!(w, PAUSE | RELOAD | SYNC | ACCOUNT) {
            self.refresh_ui(View::Refresh);
        }
    }
    fn command(&mut self, w: usize) -> Result<(), String> {
        let code = (w >> 16) as u32;
        match w & 0xffff {
            MANAGE => self.open_ui(View::Manage)?,
            PICK => self.panel(Target::current()),
            STUDIO => {
                let path = env::current_exe()
                    .map_err(|e| e.to_string())?
                    .with_file_name("Quicker-Studio.html");
                if !path.is_file() {
                    return Err("请将 Quicker-Studio.html 放到执行器同一目录".into());
                }
                if unsafe {
                    ShellExecuteW(
                        self.ui.0,
                        w!("open"),
                        wide(&path.to_string_lossy()).as_ptr(),
                        null(),
                        null(),
                        SW_SHOWNORMAL,
                    )
                } as isize
                    <= 32
                {
                    return Err("无法打开设计器".into());
                }
            }
            EXIT => unsafe { PostQuitMessage(0) },
            2 => self.ui.hide(),
            ACCOUNT | SYNC => self.account(w == SYNC)?,
            404 if code == EN_CHANGE => self.filter(self.selected()),
            406 if code == LBN_SELCHANGE => self.detail(),
            407 if code == LBN_SELCHANGE => self.select_binding(),
            FILE => {
                self.import_file(self.ui.file());
            }
            SAVE | REMOVE => self.save(w == REMOVE)?,
            RELOAD if !self.syncing => self.reload(),
            PAUSE => self.set_paused(!self.paused)?,
            CLEAR => {
                self.edit = None;
                self.ui.select(407, None);
                self.ui.set(409, "");
                self.ui.set(410, "");
                self.ui.set(411, "");
                self.ui.status("填写新的触发方式，点「绑定 / 更新」。");
            }
            _ => {}
        }
        Ok(())
    }
}

fn main() {
    if let Err(e) = start() {
        desktop::alert(&e)
    }
}

fn start() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let mut dir =
        PathBuf::from(env::var_os("APPDATA").ok_or("没有 APPDATA 目录")?).join("QuickerRS");
    let mut background = true;
    let mut cmd = MANAGE;
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--profile") => dir = args.next().ok_or("缺少配置目录")?.into(),
            Some("--manage") => background = false,
            Some("--panel") => {
                background = false;
                cmd = PICK
            }
            Some("--quit") => {
                background = false;
                cmd = EXIT
            }
            Some("--reload") => {
                background = false;
                cmd = RELOAD
            }
            Some("--background") => background = true,
            _ => {
                return Err(
                    "支持 --manage、--panel、--background、--profile 目录、--reload、--quit".into(),
                );
            }
        }
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dir = dir.canonicalize().map_err(|e| e.to_string())?;
    use sha2::{Digest, Sha256};
    let id = format!("{:x}", Sha256::digest(dir.to_string_lossy().to_lowercase()));
    let name = format!("Quicker RS · 常驻执行器   [{}]", &id[..6]);
    unsafe {
        let mutex = CreateMutexW(
            null(),
            0,
            wide(&format!("Local\\QuickerRS.Daemon.{id}")).as_ptr(),
        );
        if mutex.is_null() {
            return Err("无法建立单实例".into());
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if !background {
                let hwnd = FindWindowW(w!("#32770"), wide(&name).as_ptr());
                if !hwnd.is_null() {
                    let mut pid = 0;
                    GetWindowThreadProcessId(hwnd, &mut pid);
                    AllowSetForegroundWindow(pid);
                    PostMessageW(hwnd, COMMAND, cmd, 0);
                }
            }
            CloseHandle(mutex);
            return Ok(());
        }
        if cmd != MANAGE && cmd != PICK {
            CloseHandle(mutex);
            return Ok(());
        }
        let ui = Ui::create(&name)?;
        let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
        let tray = ui.tray(NIM_ADD, false);
        let mut app = App::new(ui, dir);
        if !tray || (!background && cmd == MANAGE) {
            app.open_ui(View::Manage)?;
        } else if cmd == PICK {
            app.panel(Target::current());
        }
        SetTimer(ui.0, 1, 1500, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.hwnd == ui.0 {
                match msg.message {
                    WM_HOTKEY => {
                        if let Some(t) = app.reg.resolve(msg.wParam) {
                            app.fire(t)
                        }
                    }
                    WM_INPUT => {
                        if let Some(t) = app.reg.raw_mouse(msg.lParam, |trigger, name| {
                            app.catalog.resolve(&app.cfg, trigger, name).is_some()
                        }) {
                            app.fire(t)
                        }
                    }
                    TRAY => {
                        match msg.lParam as u32 {
                            WM_LBUTTONUP | NIN_BALLOONUSERCLICK => app.external_command(MANAGE),
                            WM_RBUTTONUP => {
                                // TrackPopupMenu 会把隐藏的消息窗口切到前台，先保存动作目标。
                                let before = Target::current();
                                let id = ui.menu(app.paused);
                                if id == PICK {
                                    app.panel(before)
                                } else {
                                    app.external_command(id)
                                }
                            }
                            _ => {}
                        }
                    }
                    COMMAND => app.external_command(msg.wParam),
                    READY => app.completed(),
                    quicker_windows::flow::HOST_COMMAND => {
                        use quicker_windows::flow as f;
                        match msg.wParam {
                            f::OPEN_PANEL => app.request_panel(Target::current()),
                            f::OPEN_MANAGEMENT => app.external_command(MANAGE),
                            f::TOGGLE_PAUSE => app.external_command(PAUSE),
                            f::STOP_ACTIONS => app.cancel(),
                            _ => {}
                        }
                    }
                    WM_TIMER if msg.wParam == bindings::GESTURE_TIMER => {
                        if let Some(t) = app.reg.mouse_timer() {
                            app.fire(t)
                        }
                    }
                    WM_TIMER if !app.syncing && stamp(&app.cache()) != app.stamp => {
                        app.cancel();
                        app.reload();
                        app.refresh_ui(View::Refresh);
                    }
                    other if other == taskbar => {
                        ui.tray(NIM_ADD, app.paused);
                    }
                    _ => {}
                }
            }
            if IsDialogMessageW(ui.0, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        app.cancel();
        let old = app.state.take();
        drop(app);
        KillTimer(ui.0, 1);
        ui.tray(NIM_DELETE, false);
        DestroyWindow(ui.0);
        if let Some(state) = old {
            next::end_temporary_session(&state.snapshot)
        }
        CloseHandle(mutex);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mouse_routes_to_precompiled_worker_without_desktop_input() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mouse.json");
        fs::write(&file,r#"{"steps":[{"stepRunnerKey":"sys:gentempfilepath"},{"stepRunnerKey":"sys:getsysinfo"},{"stepRunnerKey":"sys:getfolderpath","inputParams":{"folder":"LocalApplicationData"}}]}"#).unwrap();
        let cfg = Config {
            bindings: vec![Binding {
                trigger: "Shift+X1".into(),
                target: format!("file:{}", file.display()),
                app: String::new(),
                param: String::new(),
            }],
        };
        let mut catalog = Catalog::new(None, &cfg);
        // 删除测试文件后仍直接执行内存中的同一份已编译程序。
        fs::remove_file(&file).unwrap();
        let t = bindings::mouse(
            RI_MOUSE_BUTTON_4_DOWN,
            0,
            windows_sys::Win32::UI::Input::KeyboardAndMouse::MOD_SHIFT,
        )
        .unwrap();
        let (choice, param) = catalog.resolve(&cfg, t, "word.exe").unwrap();
        let (tx, rx) = mpsc::channel();
        let sender = worker(0, tx, None);
        sender
            .send(Work {
                plan: choice.plan.clone().unwrap(),
                param,
                title: choice.title.clone(),
                target: Target::default(),
                options: Options::default(),
            })
            .unwrap();
        let Done::Ran(Ok(result)) = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap()
        else {
            panic!("未执行鼠标绑定")
        };
        assert!(result.contains("3 步"));
        let mut cfg = cfg;
        let mut scoped = cfg.bindings[0].clone();
        scoped.app = "Word.exe".into();
        scoped.target = bindings::DEMO.into();
        cfg.bindings.push(scoped);
        catalog.route(&cfg);
        assert_eq!(
            catalog.resolve(&cfg, t, "WORD.EXE").unwrap().0.key,
            bindings::DEMO
        );
        assert_ne!(
            catalog.resolve(&cfg, t, "other.exe").unwrap().0.key,
            bindings::DEMO
        );
        assert!(
            catalog
                .resolve(&cfg, Trigger::parse("X1").unwrap(), "other.exe")
                .is_none()
        );
    }
}
