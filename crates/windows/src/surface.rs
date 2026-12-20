//! GPUI 的生存期从第一次显示开始。只有子进程继承的匿名管道可以发来编辑命令。
use super::{App, Done, Plan, Target, post, ui::*};
use quicker_windows::{
    bridge::{Action, Command, Entry, Section, Snapshot, View},
    config::Kind,
};
use std::{
    collections::HashSet,
    env,
    io::{BufRead, BufReader, Write},
    process::{Command as Process, Stdio},
    sync::mpsc,
    thread,
};
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

struct Client {
    id: u32,
    tx: mpsc::Sender<Snapshot>,
}
#[derive(Default)]
pub(super) struct Surface {
    client: Option<Client>,
    epoch: u64,
    visible: bool,
    target: Option<Target>,
    panel_keys: HashSet<String>,
    pending_panel: Option<Target>,
    pub(super) running_key: Option<String>,
    recent: Vec<String>,
}
fn launch(app: &App) -> Result<Client, String> {
    let path = env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("quicker-ui.exe");
    let mut child = Process::new(path)
        .arg("--pipe")
        .arg(std::process::id().to_string())
        .arg(&app.dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("启动 GPUI 失败，请将 quicker-ui.exe 放在执行器旁边 · {e}"))?;
    let id = child.id();
    let mut input = child.stdin.take().ok_or("无法与 GPUI 建立写管道")?;
    let output = child.stdout.take().ok_or("无法与 GPUI 建立读管道")?;
    let (tx, rx) = mpsc::channel::<Snapshot>();
    thread::spawn(move || {
        for s in rx {
            let Ok(mut buf) = serde_json::to_vec(&s) else {
                break;
            };
            buf.push(b'\n');
            if input.write_all(&buf).is_err() {
                break;
            }
        }
    });
    let owner = app.ui.0 as isize;
    let done = app.tx.clone();
    thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Ok(c) = serde_json::from_str::<Command>(&line) {
                post(&done, owner, Done::Ui(id, Some(c)));
            }
        }
        let _ = child.wait();
        post(&done, owner, Done::Ui(id, None));
    });
    Ok(Client { id, tx })
}
impl App {
    /// 组合动作发来的 showPanel 在工作线程投递完成消息之前到达，必须先释放当前动作。
    pub(super) fn request_panel(&mut self, target: Target) {
        if self.in_flight.is_some() {
            self.surface.pending_panel = Some(target);
        } else {
            self.panel(target);
        }
    }
    pub(super) fn finish_action(&mut self, success: bool) {
        let cancelled = self
            .in_flight
            .take()
            .is_none_or(|token| token.load(std::sync::atomic::Ordering::Relaxed));
        if let Some(key) = self.surface.running_key.take()
            && success
            && !cancelled
        {
            let recent = &mut self.surface.recent;
            recent.retain(|k| k != &key);
            recent.insert(0, key);
            recent.truncate(12);
        }
        if let Some(target) = self.surface.pending_panel.take()
            && success
            && !cancelled
            && !self.paused
        {
            self.panel(target)
        }
    }
    pub(super) fn refresh_panel(&mut self) {
        // 目录重建后，同一个 key 可能已有新的动作正文。旧页面的选择必须作废。
        if self.is_picking()
            && let Err(error) = self.open_ui(View::Panel)
        {
            self.surface.target = None;
            self.surface.visible = false;
            self.ui.error(&error);
        }
    }
    pub(super) fn surface_is_visible(&self) -> bool {
        self.surface.visible
    }
    pub(super) fn is_picking(&self) -> bool {
        self.surface.target.is_some()
    }
    pub(super) fn panel(&mut self, target: Target) {
        if self.is_picking() {
            return;
        }
        if self.paused || self.in_flight.is_some() {
            self.ui.balloon("请恢复监听或等待当前动作结束后打开面板");
            return;
        }
        self.surface.target = Some(target);
        if let Err(e) = self.open_ui(View::Panel) {
            self.surface.target = None;
            self.ui.error(&e);
        }
    }
    fn entries(&self, panel: bool, app: &str) -> Vec<Entry> {
        let mut entries = vec![];
        let mut seen = HashSet::new();
        let mut add = |key: &str| {
            if !seen.insert(key.to_owned()) {
                return;
            }
            let Some(c) = self.catalog.get(key) else {
                return;
            };
            if panel && (c.plan.is_none() || matches!(c.plan, Some(Plan::Panel))) {
                return;
            }
            if panel && !self.catalog.matches_app(key, app) {
                return;
            }
            let kind = match &c.plan {
                Some(Plan::Basic(a)) => match a.kind {
                    Kind::Keys => "keys",
                    Kind::Open => "open",
                    Kind::Text => "text",
                    Kind::Flow => "flow",
                },
                Some(Plan::Flow(..)) => "flow",
                Some(Plan::Panel) => "panel",
                None => "unknown",
            };
            entries.push(Entry {
                key: key.to_owned(),
                title: c.title.clone(),
                // 账号目录的 detail 汇总了所有场景。快捷面板只检索当前应用的分组。
                detail: if panel && key.starts_with("next:") {
                    String::new()
                } else {
                    c.detail.clone()
                },
                kind: kind.into(),
                available: c.plan.is_some(),
            });
        };
        if panel {
            if let Some(s) = &self.state {
                for i in s.library.current(app) {
                    add(&format!("next:{}", s.library.actions[i].key));
                }
                // 没有放到 Next 场景的动作可由用户显式固定或放到本地页。
                // 已属于其他场景的项不能通过全局页面或最近使用记录被自动带入。
                if let Some(cfg) = &self.catalog.local {
                    let requested: HashSet<_> = cfg
                        .pinned
                        .iter()
                        .chain(
                            cfg.pages
                                .iter()
                                .filter(|p| p.applies(app))
                                .flat_map(|p| &p.keys),
                        )
                        .collect();
                    if !requested.is_empty() {
                        for remote in s.library.actions.iter().filter(|a| a.context.is_empty()) {
                            let key = format!("next:{}", remote.key);
                            if requested.contains(&key) {
                                add(&key);
                            }
                        }
                    }
                }
            }
            let mut bound = HashSet::new();
            for b in &self.cfg.bindings {
                bound.insert(b.target.as_str());
                if !b.app.is_empty() && b.app.eq_ignore_ascii_case(app) {
                    add(&b.target)
                }
            }
            for b in &self.cfg.bindings {
                if b.app.is_empty() {
                    add(&b.target)
                }
            }
            for c in &self.catalog.list {
                if c.key.starts_with("local:")
                    || (c.key.starts_with("file:") && !bound.contains(c.key.as_str()))
                {
                    add(&c.key)
                }
            }
            add(crate::bindings::DEMO);
        } else {
            for c in &self.catalog.list {
                add(&c.key)
            }
            for b in &self.cfg.bindings {
                if seen.insert(b.target.clone()) {
                    entries.push(Entry {
                        key: b.target.clone(),
                        title: format!("未加载的动作 · {}", b.trigger),
                        detail: "来源账号已退出或动作已移除。可以删除旧绑定，或重新加载动作。"
                            .into(),
                        kind: "missing".into(),
                        available: false,
                    });
                }
            }
        }
        if panel && let Some(cfg) = &self.catalog.local {
            let pins: std::collections::HashMap<_, _> =
                cfg.pinned.iter().enumerate().map(|(n, k)| (k, n)).collect();
            entries.sort_by_key(|e| pins.get(&e.key).copied().unwrap_or(usize::MAX));
        }
        entries
    }
    fn sections(&self, app: &str, entries: &[Entry]) -> Vec<Section> {
        let allowed: HashSet<_> = entries.iter().map(|e| e.key.as_str()).collect();
        let mut sections = vec![];
        if let Some(cfg) = &self.catalog.local {
            for scoped in [true, false] {
                for p in cfg
                    .pages
                    .iter()
                    .filter(|p| p.app.is_empty() != scoped && p.applies(app))
                {
                    sections.push(Section {
                        id: format!("page:{}:{}", p.app.to_ascii_lowercase(), p.name),
                        name: p.name.clone(),
                        color: Some(if scoped { 0x366acb } else { 0x087f70 }),
                        keys: p.keys.clone(),
                    })
                }
            }
            sections.push(Section {
                id: "pinned".into(),
                name: "已固定".into(),
                color: Some(0xe2a247),
                keys: cfg.pinned.clone(),
            });
        }
        sections.push(Section {
            id: "recent".into(),
            name: "最近".into(),
            color: Some(0x9067cb),
            keys: self.surface.recent.clone(),
        });
        if let Some(state) = &self.state {
            sections.extend(state.library.sections(app));
        }
        for section in &mut sections {
            let mut seen = HashSet::new();
            section
                .keys
                .retain(|k| allowed.contains(k.as_str()) && seen.insert(k.clone()));
        }
        sections.retain(|s| !s.keys.is_empty());
        sections
    }
    fn snapshot(&self, view: View) -> Snapshot {
        let app = self
            .surface
            .target
            .as_ref()
            .map(|t| t.app.clone())
            .unwrap_or_default();
        let entries = self.entries(view == View::Panel, &app);
        let account = self
            .state
            .as_ref()
            .map(|s| {
                s.snapshot
                    .user
                    .as_ref()
                    .map(|u| {
                        if u.name.is_empty() {
                            u.username.clone()
                        } else {
                            u.name.clone()
                        }
                    })
                    .unwrap_or_else(|| "已加载 Next".into())
            })
            .unwrap_or_default();
        let selected = self
            .selected()
            .map(|i| self.catalog.list[i].key.clone())
            .unwrap_or_default();
        Snapshot {
            sections: if view == View::Panel {
                self.sections(&app, &entries)
            } else {
                vec![]
            },
            pages: if view == View::Panel {
                vec![]
            } else {
                self.catalog
                    .local
                    .as_ref()
                    .map(|c| c.pages.clone())
                    .unwrap_or_default()
            },
            local: if view == View::Panel {
                Default::default()
            } else {
                self.catalog
                    .local
                    .as_ref()
                    .into_iter()
                    .flat_map(|l| &l.actions)
                    .map(|a| (a.key(), a.clone()))
                    .collect()
            },
            pinned: self
                .catalog
                .local
                .as_ref()
                .map(|l| l.pinned.clone())
                .unwrap_or_default(),
            view,
            epoch: self.surface.epoch,
            account,
            app,
            entries,
            bindings: if view == View::Panel {
                vec![]
            } else {
                self.cfg.bindings.clone()
            },
            paused: self.paused,
            syncing: self.syncing,
            status: self.ui.text(416),
            selected,
        }
    }
    pub(super) fn open_ui(&mut self, view: View) -> Result<(), String> {
        if self.surface.client.is_none() {
            self.surface.client = Some(launch(self)?);
        }
        self.surface.epoch = self.surface.epoch.wrapping_add(1);
        if view == View::Manage {
            self.surface.target = None
        }
        let snapshot = self.snapshot(view);
        self.surface.panel_keys.clear();
        if view == View::Panel {
            self.surface
                .panel_keys
                .extend(snapshot.entries.iter().map(|entry| entry.key.clone()));
        }
        let client = self.surface.client.as_ref().unwrap();
        unsafe {
            AllowSetForegroundWindow(client.id);
        }
        client
            .tx
            .send(snapshot)
            .map_err(|_| "GPUI 已断开，请重新打开".to_owned())?;
        self.surface.visible = true;
        Ok(())
    }
    pub(super) fn refresh_ui(&self, view: View) {
        if self.surface.visible
            && !self.is_picking()
            && let Some(client) = &self.surface.client
        {
            let _ = client.tx.send(self.snapshot(view));
        }
    }
    pub(super) fn handle_ui(&mut self, id: u32, command: Option<Command>) -> Result<(), String> {
        if self.surface.client.as_ref().map(|c| c.id) != Some(id) {
            return Ok(());
        }
        let Some(command) = command else {
            let visible = self.surface.visible;
            self.surface.client = None;
            self.surface.visible = false;
            self.surface.target = None;
            if visible {
                return Err("GPUI 界面已退出，执行器继续监听".into());
            }
            return Ok(());
        };
        if self.surface.epoch != command.epoch || !self.surface.visible {
            return Ok(());
        }
        let mut result = View::Refresh;
        match command.action {
            Action::Hide => {
                self.surface.visible = false;
                self.surface.target = None;
                return Ok(());
            }
            Action::Manage => return self.open_ui(View::Manage),
            Action::Pick(key) => {
                let target = self.surface.target.take().ok_or("快捷面板未打开")?;
                self.surface.visible = false;
                if !self.surface.panel_keys.contains(&key) {
                    return Err("动作不在当前面板中，请重新选择".into());
                }
                if self.paused || self.in_flight.is_some() {
                    return Err("执行器暂停或正忙".into());
                }
                let c = self.catalog.get(&key).ok_or("动作已变化，请重新选择")?;
                let plan = c.plan.clone().ok_or("该动作暂不支持")?;
                target.restore();
                self.start_action(plan, key, c.title.clone(), String::new(), target);
                return Ok(());
            }
            _ if self.is_picking() => return Err("请先打开管理页".into()),
            Action::Import => {
                if let Some(file) = self.ui.file() {
                    result = self.add_flow(file)?
                }
            }
            Action::Local(was, item) => {
                result = self.edit_local(was.map(|a| *a), item.map(|a| *a))?
            }
            Action::Pin(key, on) => {
                self.pin(&key, on)?;
            }
            Action::Pages(before, after) => result = self.save_pages(before, after)?,
            Action::Save(original, value) => {
                let mut cfg = self.cfg.clone();
                let choice = self.catalog.get(&value.target).ok_or("请先选择动作")?;
                if choice.plan.is_none() {
                    return Err(choice.detail.clone());
                }
                if !self.catalog.matches_app(&value.target, &value.app) {
                    return Err("请将生效范围设为动作限定的应用。".into());
                }
                if !value.param.is_empty() && !matches!(choice.plan, Some(Plan::Flow(..))) {
                    return Err("仅组合动作接受参数".into());
                }
                if let Some(old) = original {
                    let row = cfg
                        .bindings
                        .iter_mut()
                        .find(|b| **b == old)
                        .ok_or("原绑定已修改，请重载")?;
                    *row = value;
                } else {
                    cfg.bindings.push(value);
                }
                self.persist(cfg)?;
                result = View::Saved;
            }
            Action::Remove(old) => {
                let mut cfg = self.cfg.clone();
                let i = cfg
                    .bindings
                    .iter()
                    .position(|b| *b == old)
                    .ok_or("绑定已变化，请重载")?;
                cfg.bindings.remove(i);
                self.persist(cfg)?;
                result = View::Saved;
            }
            Action::Account => self.command(ACCOUNT)?,
            Action::Sync => self.command(SYNC)?,
            Action::Pause => self.command(PAUSE)?,
            Action::Reload => self.command(RELOAD)?,
            Action::Studio => {
                self.command(STUDIO)?;
                return Ok(());
            }
        }
        self.refresh_ui(result);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Binding, Config, bindings::DEMO};
    use quicker_windows::next;
    use serde_json::json;
    use std::{
        fs,
        path::Path,
        sync::{Arc, atomic::AtomicBool},
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyWindow, IsWindowVisible};

    // 使用自建隐藏消息窗口与模拟管道。不启动 GPUI，不注册触发键，也不发送桌面输入。
    fn fixture(test: impl FnOnce(&mut App, &mpsc::Receiver<Snapshot>, &Path)) {
        let dir = tempfile::tempdir().unwrap();
        Config { bindings: vec![] }
            .save(&dir.path().join("triggers.json"))
            .unwrap();
        let ui = Ui::create("Quicker RS · 路由测试").unwrap();
        let mut app = App::new(ui, dir.path().to_owned());
        let (tx, rx) = mpsc::channel();
        app.surface.client = Some(Client {
            id: std::process::id(),
            tx,
        });
        test(&mut app, &rx, dir.path());
        drop(app);
        unsafe {
            assert_eq!(IsWindowVisible(ui.0), 0);
            DestroyWindow(ui.0);
        }
    }
    fn send(app: &mut App, epoch: u64, action: Action) -> Result<(), String> {
        app.handle_ui(std::process::id(), Some(Command { epoch, action }))
    }

    #[test]
    fn unavailable_targets_can_be_unbound_and_local_scopes_are_enforced() {
        fixture(|app, rx, root| {
            app.set_paused(true).unwrap();
            let missing = Binding {
                target: "next:deleted:abc".into(),
                app: String::new(),
                param: String::new(),
                trigger: "Ctrl+Alt+F22".into(),
            };
            app.persist(Config {
                bindings: vec![missing.clone()],
            })
            .unwrap();
            app.open_ui(View::Manage).unwrap();
            let state = rx.try_recv().unwrap();
            assert!(
                state
                    .entries
                    .iter()
                    .any(|e| e.key == missing.target && !e.available)
            );
            send(app, state.epoch, Action::Remove(missing)).unwrap();
            assert!(app.cfg.bindings.is_empty());
            let path = root.join("test.json");
            fs::write(&path, r#"{"steps":[{"stepRunnerKey":"sys:comment"}]}"#).unwrap();
            app.add_flow(path.to_string_lossy().into_owned()).unwrap();
            let item = app.catalog.local.as_ref().unwrap().actions[0].clone();
            let mut scoped = item.clone();
            scoped.app = "notepad.exe".into();
            app.edit_local(Some(item), Some(scoped.clone())).unwrap();
            let mut b = Binding {
                target: scoped.key(),
                app: String::new(),
                param: String::new(),
                trigger: "Ctrl+Alt+F22".into(),
            };
            assert!(send(app, state.epoch, Action::Save(None, b.clone())).is_err());
            b.app = "NOTEPAD.EXE".into();
            send(app, state.epoch, Action::Save(None, b.clone())).unwrap();
            let key = crate::bindings::Trigger::parse(&b.trigger).unwrap();
            assert!(app.catalog.resolve(&app.cfg, key, "notepad.exe").is_some());
            assert!(app.catalog.resolve(&app.cfg, key, "other.exe").is_none());
            let mut revised = scoped.clone();
            revised.app = "other.exe".into();
            assert!(app.edit_local(Some(scoped), Some(revised)).is_err());
        });
    }
    #[test]
    fn deferred_panel_requires_success_and_active_token() {
        fixture(|app, rx, _| {
            for (success, cancel) in [(false, false), (true, true), (true, false)] {
                app.in_flight = Some(Arc::new(AtomicBool::new(cancel)));
                let mut target = Target::default();
                target.app = "editor.exe".into();
                app.request_panel(target);
                assert!(!app.is_picking());
                assert!(rx.try_recv().is_err());
                app.finish_action(success);
                assert!(app.in_flight.is_none());
                if !success || cancel {
                    assert!(rx.try_recv().is_err());
                    continue;
                }
                let panel = rx.try_recv().unwrap();
                assert_eq!(panel.view, View::Panel);
                assert_eq!(panel.app, "editor.exe");
                assert!(app.is_picking());
            }
        });
    }

    #[test]
    fn reload_invalidates_old_panel_and_rejects_invisible_actions() {
        fixture(|app, rx, _| {
            app.panel(Target::default());
            let old = rx.try_recv().unwrap();
            assert!(old.entries.iter().any(|e| e.key == DEMO));
            app.external_command(RELOAD);
            let current = rx.try_recv().unwrap();
            assert_ne!(old.epoch, current.epoch);
            send(app, old.epoch, Action::Pick(DEMO.into())).unwrap();
            assert!(app.is_picking());
            assert!(app.in_flight.is_none());
            assert!(
                send(
                    app,
                    current.epoch,
                    Action::Pick(crate::bindings::PANEL.into())
                )
                .is_err()
            );
            assert!(!app.is_picking());
            assert!(app.in_flight.is_none());
        });
    }

    #[test]
    fn manager_receives_external_updates_and_import_cancellation_is_neutral() {
        fixture(|app, rx, root| {
            app.open_ui(View::Manage).unwrap();
            let epoch = rx.try_recv().unwrap().epoch;
            let previous = app.selected().unwrap();
            assert_eq!(app.import_file(None), View::Refresh);
            assert_eq!(app.selected(), Some(previous));
            let file = root.join("local.json");
            fs::write(&file, r#"{"steps":[{"stepRunnerKey":"sys:comment"}]}"#).unwrap();
            assert_eq!(
                app.import_file(Some(file.to_string_lossy().into_owned())),
                View::Imported
            );
            assert_eq!(
                app.snapshot(View::Imported).selected,
                format!("file:{}", file.display())
            );
            for command in [PAUSE, RELOAD] {
                app.external_command(command);
                let data = rx.try_recv().unwrap();
                assert_eq!(data.view, View::Refresh);
                assert_eq!(data.epoch, epoch);
                assert!(data.paused);
            }
        });
    }

    #[test]
    fn custom_pages_and_recents_are_scoped_and_never_authorize_unknown_targets() {
        use quicker_windows::config::Page;
        fixture(|app, rx, root| {
            app.open_ui(View::Manage).unwrap();
            let original = rx.try_recv().unwrap();
            let key = original.local.keys().next().unwrap().clone();
            let before = original.pages;
            let user = Page {
                name: "工作".into(),
                app: "word.exe".into(),
                keys: vec![key.clone(), DEMO.into()],
            };
            let common = Page {
                name: "工作".into(),
                app: String::new(),
                keys: vec![DEMO.into()],
            };
            let pages = vec![common.clone(), user.clone()];
            send(
                app,
                original.epoch,
                Action::Pages(before.clone(), pages.clone()),
            )
            .unwrap();
            let saved = rx.try_recv().unwrap();
            assert_eq!(saved.view, View::PageSaved);
            assert_eq!(saved.pages, pages);
            assert!(send(app, original.epoch, Action::Pages(before, vec![])).is_err());
            let update = |p: Page| Action::Pages(pages.clone(), vec![p]);
            assert!(
                send(
                    app,
                    original.epoch,
                    update(Page {
                        keys: vec!["next:missing:secret".into()],
                        ..common.clone()
                    })
                )
                .is_err()
            );
            assert!(
                send(
                    app,
                    original.epoch,
                    update(Page {
                        keys: vec![crate::bindings::PANEL.into()],
                        ..common.clone()
                    })
                )
                .is_err()
            );
            assert!(
                send(
                    app,
                    original.epoch,
                    Action::Pages(pages.clone(), vec![common.clone(), common.clone()])
                )
                .is_err()
            );
            let read = quicker_windows::config::Config::parse(
                &fs::read_to_string(root.join("actions.json")).unwrap(),
            )
            .unwrap();
            assert_eq!(read.pages, pages);
            for (successful, cancelled) in
                [(false, false), (true, true), (true, false), (true, false)]
            {
                app.surface.running_key = Some(key.clone());
                app.in_flight = Some(Arc::new(AtomicBool::new(cancelled)));
                app.finish_action(successful);
                assert_eq!(
                    app.surface.recent.len(),
                    usize::from(successful && !cancelled)
                );
            }
            let entries = app.entries(true, "Word.EXE");
            let word = app.sections("Word.EXE", &entries);
            assert_eq!(word[0].keys, user.keys);
            assert_eq!(word[1].keys, common.keys);
            assert_eq!(word[2].keys, [key]);
            assert_ne!(word[0].id, word[1].id);
            let other = app.sections("edit.exe", &app.entries(true, "edit.exe"));
            assert_eq!(other[0].id, word[1].id);
            assert!(other.iter().all(|s| s.id != word[0].id));
        });
    }
    #[test]
    fn panel_applies_next_scenes_and_local_app_restrictions() {
        fixture(|app, _, root| {
            let file = root.join("word.json");
            let local = root.join("editor.json");
            let body = r#"{"steps":[{"stepRunnerKey":"sys:comment"}]}"#;
            for path in [&file, &local] {
                fs::write(path, body).unwrap()
            }
            fs::write(
                root.join("actions.json"),
                json!({"hotkey":"Ctrl+Alt+F9","actions":[
                    {"name":"本地动作","kind":"flow","value":local,"app":"EDITOR.EXE"}
                ]})
                .to_string(),
            )
            .unwrap();
            let scoped = format!("file:{}", file.display());
            let editor = format!("file:{}", local.display());
            app.cfg.bindings = vec![Binding {
                trigger: "X1".into(),
                target: scoped.clone(),
                app: "word.exe".into(),
                param: String::new(),
            }];
            let items=["word","common"].map(|id|json!({"meta":{"key":id,"id":id,"title":id,"type":1,"etag":"1"},"content":body}));
            let snapshot = serde_json::from_value(json!({
                "origin":"test","scope":"demo","items":items,"synced_at":"test","scenes":[
                {"exe":"_global","name":"global","groups":[],"entries":[{"actionId":"common"}]},
                {"exe":"word","name":"Word","groups":[],"entries":[{"actionId":"word"}]}]
            }))
            .unwrap();
            app.state = Some(next::State::with_profile(snapshot, Some(root)));
            app.catalog =
                super::super::Catalog::with_profile(app.state.as_ref(), &app.cfg, Some(root));
            let keys = |panel, app_name| {
                app.entries(panel, app_name)
                    .into_iter()
                    .map(|e| e.key)
                    .collect::<HashSet<_>>()
            };
            let word = keys(true, "Word.exe");
            assert!(word.contains("next:demo:word") && word.contains("next:demo:common"));
            assert!(word.contains(&scoped) && !word.contains(&editor));
            let other = keys(true, "editor.exe");
            assert!(!other.contains("next:demo:word") && other.contains("next:demo:common"));
            assert!(!other.contains(&scoped) && other.contains(&editor));
            let recent = vec!["next:demo:word".to_owned(), scoped.clone()];
            let manager = keys(false, "");
            assert!(
                manager.contains("next:demo:word")
                    && manager.contains(&scoped)
                    && manager.contains(&editor)
            );
            app.surface.recent = recent.clone();
            app.catalog.local.as_mut().unwrap().pinned = recent.clone();
            app.catalog.local.as_mut().unwrap().pages = vec![quicker_windows::config::Page {
                name: "文档".into(),
                app: String::new(),
                keys: recent.clone(),
            }];
            let other = app.entries(true, "editor.exe");
            assert!(!other.iter().any(|e| recent.contains(&e.key)));
            assert!(
                app.sections("editor.exe", &other)
                    .iter()
                    .all(|s| s.keys.iter().all(|k| !recent.contains(k)))
            );
            assert_eq!(
                app.sections("word.exe", &app.entries(true, "word.exe"))[0].keys,
                recent
            );
        });
    }
}
