#![windows_subsystem = "windows"]

mod config;
mod desktop;
mod editor;
mod icons;
mod keys;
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

enum Event {
    Show,
    Hide,
    Toggle,
    Blur,
    Quit,
    Config,
    Run(Action),
    Edit(Option<usize>),
    Edited(Option<usize>, Result<Edit, String>),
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

    cx.spawn(async move |cx| {
        instance.ready();
        let mut editing = false;
        while let Ok(event) = rx.recv().await {
            if editing && !matches!(event, Event::Edited(..) | Event::Quit) {
                continue;
            }
            let visible = desktop::visible(hwnd);
            let mut error = None;
            match event {
                Event::Quit => {
                    drop(shell);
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
                    if !desktop::focused(hwnd) {
                        target = Target::current();
                    }
                    let loaded = store.reload();
                    error = loaded.and(shell.bind(&store.config)).err();
                }
                Event::Config => {
                    desktop::hide(hwnd);
                    if let Err(err) = Command::new("notepad.exe").arg(&store.path).spawn() {
                        desktop::alert(&err.to_string());
                    }
                    continue;
                }
                Event::Run(action) => {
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
                    thread::spawn(move || {
                        if let Err(error) = original.run(action) {
                            desktop::alert(&error);
                        }
                    });
                    continue;
                }
                Event::Edit(index) => {
                    if !visible {
                        continue;
                    }
                    editing = true;
                    let old = index.and_then(|i| store.config.actions.get(i).cloned());
                    let owner = hwnd as isize;
                    thread::spawn(move || send(Event::Edited(index, editor::edit(old, owner))));
                    continue;
                }
                Event::Edited(index, edit) => {
                    editing = false;
                    match edit {
                        Ok(Edit::Cancel) => {}
                        Ok(Edit::Save(a)) => error = store.change(index, Some(a)).err(),
                        Ok(Edit::Delete) => error = store.change(index, None).err(),
                        Err(e) => error = Some(e),
                    }
                }
            }
            if panel
                .update(cx, |panel, window, cx| {
                    panel.reset(store.config.clone(), target.app.clone(), error, window, cx);
                })
                .is_err()
            {
                break;
            }
            desktop::show(shell.hwnd);
        }
    })
    .detach();
    Ok(())
}
