#![windows_subsystem = "windows"]
//! GPUI 展示进程。关闭管道后退出，不注册热键，也不加载登录凭据或执行动作。
mod field;
mod frame;
mod glyphs;
mod manager;
mod quick;
use gpui::{
    App, Application, Bounds, Context, Entity, TitlebarOptions, Window, WindowBounds, WindowKind,
    WindowOptions, div, prelude::*, px, size,
};
use quicker_windows::{
    bridge::{Action, Command, Snapshot, View},
    desktop,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    io::{self, BufRead, Write},
    sync::OnceLock,
    thread,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

enum Event {
    In(Snapshot),
    Out(Command),
    Quit,
}
static TX: OnceLock<async_channel::Sender<Event>> = OnceLock::new();
fn dispatch(event: Event) {
    if let Some(tx) = TX.get() {
        let _ = tx.try_send(event);
    }
}
pub(crate) fn send(epoch: u64, action: Action) {
    dispatch(Event::Out(Command { epoch, action }));
}

struct Root {
    quick: Entity<quick::Quick>,
    manager: Entity<manager::Manager>,
    panel: bool,
    visible: bool,
    epoch: u64,
}
impl Root {
    fn new(window: &mut Window, profile: std::path::PathBuf, cx: &mut Context<Self>) -> Self {
        cx.observe_window_activation(window, |this, window, _| {
            // 管理窗口切换为面板会短暂隐藏。GPUI 延迟投递的旧失焦消息不能关闭新面板。
            if this.panel
                && this.visible
                && !window.is_window_active()
                && unsafe { GetForegroundWindow() != handle(window) }
            {
                send(this.epoch, Action::Hide)
            }
        })
        .detach();
        Self {
            quick: cx.new(quick::Quick::new),
            manager: cx.new(|cx| manager::Manager::new(profile, cx)),
            panel: false,
            visible: false,
            epoch: 0,
        }
    }
    fn show(&mut self, data: Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        let opening = matches!(data.view, View::Panel | View::Manage);
        if !opening && (data.epoch != self.epoch || self.panel || !self.visible) {
            return;
        }
        self.epoch = data.epoch;
        self.panel = data.view == View::Panel;
        if self.panel {
            self.manager.update(cx, |m, cx| m.dismiss(cx));
            self.quick.update(cx, |v, cx| v.show(data, window, cx));
        } else {
            self.manager.update(cx, |v, cx| v.show(data, window, cx));
        }
        if opening {
            self.visible = true;
        }
        cx.notify();
    }
}
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .when(self.panel, |s| s.child(self.quick.clone()))
            .when(!self.panel, |s| s.child(self.manager.clone()))
    }
}
fn handle(window: &Window) -> HWND {
    let RawWindowHandle::Win32(h) = HasWindowHandle::window_handle(window)
        .expect("需要 Windows 窗口")
        .as_raw()
    else {
        unreachable!()
    };
    h.hwnd.get() as _
}
#[derive(Default)]
struct Frame {
    panel: Option<bool>,
    manager: Option<WINDOWPLACEMENT>,
}
impl Frame {
    fn remember(&mut self, hwnd: HWND) {
        if self.panel != Some(false) || !desktop::visible(hwnd) {
            return;
        }
        unsafe {
            let mut saved = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            if GetWindowPlacement(hwnd, &mut saved) != 0 {
                saved.showCmd = if IsZoomed(hwnd) != 0
                    || (IsIconic(hwnd) != 0 && saved.flags & WPF_RESTORETOMAXIMIZED != 0)
                {
                    SW_SHOWMAXIMIZED as u32
                } else {
                    SW_SHOWNORMAL as u32
                };
                self.manager = Some(saved);
            }
        }
    }
    fn show(&mut self, hwnd: HWND, panel: bool) -> bool {
        self.remember(hwnd);
        unsafe {
            let changed = self.panel != Some(panel);
            if changed {
                if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                if desktop::visible(hwnd) {
                    desktop::hide(hwnd);
                }
                frame::configure(hwnd, panel);
                self.panel = Some(panel);
            }
            if !panel
                && let Some(placement) = &self.manager
                && SetWindowPlacement(hwnd, placement) != 0
            {
                SetForegroundWindow(hwnd);
                return true;
            }
        }
        false
    }
}
fn position(hwnd: HWND, panel: bool) {
    unsafe {
        let mut point = POINT::default();
        GetCursorPos(&mut point);
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info);
        let r = info.rcWork;
        let (mut dpi, mut dy) = (96, 96);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy);
        let scale = |v: i32| (v * dpi as i32 + 48) / 96;
        let (w, h) = if panel {
            (scale(460), scale(470))
        } else {
            (scale(1008), scale(654))
        };
        let w = w.min(r.right - r.left);
        let h = h.min(r.bottom - r.top);
        let (x, y) = if panel {
            (
                (point.x - w / 2).clamp(r.left, r.right - w),
                (point.y - h / 2).clamp(r.top, r.bottom - h),
            )
        } else {
            ((r.left + r.right - w) / 2, (r.top + r.bottom - h) / 2)
        };
        SetWindowPos(
            hwnd,
            if panel { HWND_TOPMOST } else { HWND_NOTOPMOST },
            x,
            y,
            w,
            h,
            SWP_SHOWWINDOW | SWP_FRAMECHANGED,
        );
        SetForegroundWindow(hwnd);
    }
}
fn main() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--pipe")) {
        if let Ok(path) = std::env::current_exe() {
            let _ = std::process::Command::new(path.with_file_name("quicker-daemon.exe"))
                .arg("--manage")
                .spawn();
        }
        return;
    }
    let Some(parent) = args.next().and_then(|s| s.to_str()?.parse::<u32>().ok()) else {
        return;
    };
    let Some(profile) = args.next().map(std::path::PathBuf::from) else {
        return;
    };
    let (tx, rx) = async_channel::unbounded();
    let _ = TX.set(tx);
    thread::spawn(|| {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if let Ok(d) = serde_json::from_str::<Snapshot>(&line) {
                dispatch(Event::In(d))
            }
        }
        dispatch(Event::Quit)
    });
    Application::new()
        .with_assets(glyphs::Glyphs)
        .run(move |cx: &mut App| {
            field::init(cx);
            let bounds = Bounds::centered(None, size(px(1008.), px(654.)), cx);
            let Ok(root) = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Quicker RS".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    kind: WindowKind::Normal,
                    focus: false,
                    show: false,
                    is_resizable: true,
                    is_minimizable: true,
                    is_movable: true,
                    ..Default::default()
                },
                |window, cx| {
                    let entity = cx.new(|cx| Root::new(window, profile, cx));
                    let weak = entity.downgrade();
                    window.on_window_should_close(cx, move |_, cx| {
                        if let Some(e) = weak.upgrade() {
                            send(e.read(cx).epoch, Action::Hide);
                        }
                        false
                    });
                    entity
                },
            ) else {
                cx.quit();
                return;
            };
            let Ok(hwnd) = root.update(cx, |_, window, _| handle(window)) else {
                return;
            };
            cx.spawn(async move |cx| {
                let mut frame = Frame::default();
                while let Ok(msg) = rx.recv().await {
                    match msg {
                        Event::Quit => break,
                        Event::In(d) => {
                            let view = d.view;
                            if root.update(cx, |v, w, cx| v.show(d, w, cx)).is_err() {
                                break;
                            }
                            // Windows 同步发送 WM_SIZE。先结束对窗口的可变借用再移动，以便引擎重排。
                            if matches!(view, View::Panel | View::Manage) {
                                let panel = view == View::Panel;
                                if !frame.show(hwnd, panel) {
                                    position(hwnd, panel)
                                }
                            }
                        }
                        Event::Out(cmd) => {
                            let ok = root
                                .update(cx, |v, _, cx| {
                                    if cmd.epoch != v.epoch || !v.visible {
                                        return false;
                                    }
                                    if matches!(
                                        cmd.action,
                                        Action::Pick(_) | Action::Hide | Action::Manage
                                    ) {
                                        v.visible = false;
                                        v.manager.update(cx, |m, cx| m.dismiss(cx));
                                    }
                                    true
                                })
                                .unwrap_or(false);
                            if !ok {
                                continue;
                            }
                            unsafe {
                                AllowSetForegroundWindow(parent);
                            }
                            if matches!(cmd.action, Action::Pick(_) | Action::Hide | Action::Manage)
                            {
                                frame.remember(hwnd);
                                desktop::hide(hwnd);
                            }
                            let Ok(mut line) = serde_json::to_vec(&cmd) else {
                                continue;
                            };
                            line.push(b'\n');
                            let mut sink = io::stdout().lock();
                            if sink.write_all(&line).and_then(|_| sink.flush()).is_err() {
                                break;
                            }
                        }
                    }
                }
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
