#![windows_subsystem = "windows"]

mod account;
mod config;
mod desktop;
mod editor;
mod flow;
mod icons;
mod keys;
mod next;
mod panel;
mod shell;

use config::{Action, Kind, Store};
use desktop::{HEIGHT, Target, WIDTH};
use editor::Edit;
use gpui::{
    App, Application, Bounds, TitlebarOptions, WindowBounds, WindowKind, WindowOptions, prelude::*,
    px, size,
};
use panel::Panel;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use shell::{Shell, send};
use std::{env, path::PathBuf, process::Command, thread};

#[derive(Clone)]
enum Slot {
    Local(Option<usize>),
    Next(String),
}

enum SyncOutcome {
    Loaded(next::State),
    SignedOut { revoked: bool },
}

enum Event {
    Show,
    Hide,
    Toggle,
    Blur,
    Quit,
    Config,
    Run(Action, bool),
    Flow(String),
    Edit(Slot),
    Edited(Slot, Result<Edit, String>),
    Account,
    Sync,
    Requested(Result<next::Request, String>),
    Progress(usize, usize),
    Synced(Result<SyncOutcome, next::Failure>),
}

fn main() {
    let Some(instance) = shell::Instance::acquire() else {
        return;
    };
    let Some(dir) = env::var_os("APPDATA") else {
        desktop::alert("无法定位 APPDATA 目录");
        return;
    };
    let path = PathBuf::from(dir).join("QuickerRS").join("actions.json");
    let background = env::args_os().any(|s| s == "--background");
    Application::new()
        .with_assets(icons::Icons)
        .run(move |cx: &mut App| {
            if let Err(error) = start(cx, Store::new(path), background, instance) {
                desktop::alert(&error);
                cx.quit();
            }
        });
}

fn start(
    cx: &mut App,
    mut store: Store,
    background: bool,
    instance: shell::Instance,
) -> Result<(), String> {
    let mut target = Target::current();
    let bounds = Bounds::centered(None, size(px(WIDTH as f32), px(HEIGHT as f32)), cx);
    let panel = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Quicker RS".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                kind: WindowKind::PopUp,
                focus: false,
                show: false,
                is_resizable: false,
                is_minimizable: false,
                is_movable: false,
                ..Default::default()
            },
            |_, cx| cx.new(|cx| Panel::new(store.config.clone(), cx)),
        )
        .map_err(|e| e.to_string())?;
    let hwnd = panel
        .update(cx, |_, window, _| {
            match HasWindowHandle::window_handle(window).ok()?.as_raw() {
                RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as _),
                _ => None,
            }
        })
        .map_err(|e| e.to_string())?
        .ok_or("找不到面板窗口")?;
    let (tx, rx) = async_channel::unbounded();
    let mut shell = Shell::install(hwnd, tx)?;
    let loaded = store.reload();
    let bound = shell.bind(&store.config);
    if !background || loaded.is_err() || bound.is_err() {
        send(Event::Show);
    }

    let cache = store.path.with_file_name("next.bin");
    let mut cache_issue = None;
    let mut next = match next::load(&cache) {
        Ok(snapshot) => snapshot.map(next::State::new),
        Err(e) => {
            cache_issue = Some(e);
            None
        }
    };
    cx.spawn(async move |cx| {
        instance.ready();
        let mut editing = false;
        let mut syncing = false;
        let mut notice = None;
        while let Ok(event) = rx.recv().await {
            if editing
                && !matches!(
                    event,
                    Event::Edited(..) | Event::Requested(..) | Event::Quit
                )
            {
                continue;
            }
            let mut reset_source = false;
            let mut local_added = false;
            let mut open = true;
            let visible = desktop::visible(hwnd);
            let mut error = None;
            match event {
                Event::Quit => {
                    drop(shell);
                    if let Some(state) = &next {
                        next::end_temporary_session(&state.snapshot);
                    }
                    let _ = cx.update(|cx| cx.quit());
                    return;
                }
                Event::Blur => {
                    if visible && !desktop::focused(hwnd) {
                        desktop::hide(hwnd);
                    }
                    continue;
                }
                Event::Hide | Event::Toggle if visible => {
                    if desktop::focused(hwnd) {
                        target.restore();
                    }
                    desktop::hide(hwnd);
                    continue;
                }
                Event::Hide => continue,
                Event::Show | Event::Toggle => {
                    if !syncing {
                        notice = None;
                    }
                    if !desktop::focused(hwnd) {
                        target = Target::current();
                    }
                    let loaded = store.reload();
                    error = loaded
                        .and(shell.bind(&store.config))
                        .err()
                        .or_else(|| cache_issue.take());
                }
                Event::Config => {
                    desktop::hide(hwnd);
                    if let Err(err) = Command::new("notepad.exe").arg(&store.path).spawn() {
                        desktop::alert(&err.to_string());
                    }
                    continue;
                }
                Event::Flow(id) => {
                    if !visible || !desktop::focused(hwnd) {
                        continue;
                    }
                    let Some(state) = &next else {
                        continue;
                    };
                    let engine = state.library.engine.clone();
                    target.restore();
                    desktop::hide(hwnd);
                    let owner = hwnd as isize;
                    let original = target.clone();
                    thread::spawn(move || {
                        if let Err(e) = flow::run(&engine, &id, original, owner) {
                            desktop::alert(&e.to_string());
                        }
                    });
                    continue;
                }
                Event::Run(action, from_next) => {
                    if !visible {
                        continue;
                    }
                    if action.kind != Kind::Open {
                        if !desktop::focused(hwnd) {
                            continue;
                        }
                        target.restore();
                    }
                    desktop::hide(hwnd);
                    let original = target.clone();
                    let owner = hwnd as isize;
                    thread::spawn(move || {
                        if action.kind == Kind::Flow {
                            if let Err(e) = flow::run_file(&action.value, original, owner) {
                                desktop::alert(&e.to_string());
                            }
                            return;
                        }
                        if from_next && action.kind == Kind::Open && !desktop::confirm_open(&action)
                        {
                            return;
                        }
                        if let Err(error) = original.run(action) {
                            desktop::alert(&error);
                        }
                    });
                    continue;
                }
                Event::Account | Event::Sync if visible && !syncing => {
                    editing = true;
                    let refresh = matches!(event, Event::Sync);
                    let owner = hwnd as isize;
                    let prior = next.as_ref().map(|s| s.snapshot.clone());
                    thread::spawn(move || {
                        send(Event::Requested(account::open(
                            owner,
                            prior.as_deref(),
                            refresh,
                        )))
                    });
                    continue;
                }
                Event::Account | Event::Sync => continue,
                Event::Requested(result) => {
                    editing = false;
                    match result {
                        Err(e) => error = Some(e),
                        Ok(next::Request::Cancel) => continue,
                        Ok(request) => {
                            syncing = true;
                            notice = Some("正在连接 Quicker Next…".to_owned());
                            let prior = next.as_ref().map(|s| s.snapshot.clone());
                            let path = cache.clone();
                            thread::spawn(move || {
                                let result = match request {
                                    next::Request::Clear => next::forget(&path, prior.as_deref())
                                        .map(|revoked| SyncOutcome::SignedOut { revoked })
                                        .map_err(next::Failure::Other),
                                    next::Request::Pull(login) => {
                                        next::pull(&path, login, prior.as_deref(), |n, total| {
                                            send(Event::Progress(n, total))
                                        })
                                        .map(|s| SyncOutcome::Loaded(next::State::new(s)))
                                    }
                                    next::Request::Cancel => return,
                                };
                                drop(prior);
                                send(Event::Synced(result));
                            });
                        }
                    }
                    open = false;
                }
                Event::Progress(n, total) => {
                    notice = Some(format!("正在拉取 Next 正文   {n} / {total}"));
                    let _ = panel.update(cx, |p, _, cx| {
                        p.notice = notice.clone();
                        cx.notify();
                    });
                    continue;
                }
                Event::Synced(result) => {
                    syncing = false;
                    open = false;
                    match result {
                        Ok(SyncOutcome::Loaded(state)) => {
                            notice = Some(state.snapshot.summary());
                            next = Some(state);
                            reset_source = true;
                        }
                        Ok(SyncOutcome::SignedOut { revoked }) => {
                            next = None;
                            reset_source = true;
                            notice = Some(
                                if revoked {
                                    "已退出并清除本机账号缓存"
                                } else {
                                    "本机已退出，未能确认服务端会话已撤销"
                                }
                                .into(),
                            );
                        }
                        Err(next::Failure::Expired) => {
                            if let Some(s) = next
                                .as_mut()
                                .and_then(|s| std::sync::Arc::get_mut(&mut s.snapshot))
                            {
                                s.expire();
                            }
                            notice = None;
                            cache_issue = Some("登录已失效，按 Ctrl + R 重新登录".into());
                        }
                        Err(next::Failure::Other(e)) => {
                            notice = None;
                            cache_issue = Some(e);
                        }
                    }
                    if visible {
                        error = cache_issue.take();
                    }
                }
                Event::Edit(slot) => {
                    if !visible || syncing {
                        continue;
                    }
                    let (old, binding) = match &slot {
                        Slot::Local(index) => (
                            index.and_then(|i| store.config.actions.get(i).cloned()),
                            None,
                        ),
                        Slot::Next(key) => {
                            let Some(remote) = next
                                .as_ref()
                                .and_then(|s| s.library.actions.iter().find(|a| &a.key == key))
                            else {
                                continue;
                            };
                            let custom = store.config.bindings.get(key);
                            let initial = custom
                                .or(remote.action.as_ref())
                                .cloned()
                                .unwrap_or_else(|| Action {
                                    name: remote.name.clone(),
                                    kind: Kind::Open,
                                    app: String::new(),
                                    alias: String::new(),
                                    value: String::new(),
                                });
                            let id = key.split_once(':').map_or(key.as_str(), |(_, id)| id);
                            let source = next
                                .as_ref()
                                .and_then(|s| s.snapshot.source(id))
                                .unwrap_or_default()
                                .to_owned();
                            (
                                Some(initial),
                                Some(editor::Binding {
                                    id: id.to_owned(),
                                    bound: custom.is_some(),
                                    source,
                                }),
                            )
                        }
                    };
                    editing = true;
                    let owner = hwnd as isize;
                    thread::spawn(move || {
                        send(Event::Edited(slot, editor::edit(old, owner, binding)))
                    });
                    continue;
                }
                Event::Edited(slot, edit) => {
                    editing = false;
                    notice = None;
                    match edit {
                        Ok(Edit::Cancel) => continue,
                        Ok(change) => {
                            local_added = matches!(slot, Slot::Local(None));
                            let action = if let Edit::Save(a) = change {
                                Some(a)
                            } else {
                                None
                            };
                            error = match slot {
                                Slot::Local(index) => store.change(index, action),
                                Slot::Next(key) => store.bind(key, action),
                            }
                            .err();
                        }
                        Err(e) => error = Some(e),
                    }
                }
            }
            if panel
                .update(cx, |panel, window, cx| {
                    panel.set_source(next.as_ref().map(|s| s.library.clone()), reset_source);
                    if local_added {
                        panel.show_local();
                    }
                    panel.reset(store.config.clone(), target.app.clone(), error, window, cx);
                    panel.notice = notice.clone();
                })
                .is_err()
            {
                break;
            }
            if open {
                desktop::show(shell.hwnd);
            }
        }
    })
    .detach();
    Ok(())
}
