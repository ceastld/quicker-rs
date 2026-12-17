//! 在 GPUI 的窗口线程收取系统消息，只经通道请求 UI 更新，避免重入渲染。
use crate::{
    Event,
    config::Config,
    keys::{self, Chord},
};
use async_channel::Sender;
use std::{
    ptr::{null, null_mut},
    sync::OnceLock,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{CreateEventW, SetEvent, WaitForSingleObject},
        },
        UI::{
            Input::{KeyboardAndMouse::*, *},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const TRAY: u32 = WM_APP + 70;
const SHOW: u32 = WM_APP + 71;
static EVENTS: OnceLock<Sender<Event>> = OnceLock::new();
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

pub fn send(event: Event) {
    if let Some(sender) = EVENTS.get() {
        let _ = sender.try_send(event);
    }
}

pub struct Instance(HANDLE);

impl Instance {
    pub fn acquire() -> Option<Self> {
        unsafe {
            // 命名事件同时标记单实例与就绪状态。GPUI 初始化显卡时可能还没有 HWND。
            let handle = CreateEventW(null(), 1, 0, w!("Local\\QuickerRS.Ready.01"));
            if handle.is_null() {
                return None;
            }
            let instance = Instance(handle);
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return Some(instance);
            }
            if WaitForSingleObject(handle, 5000) != WAIT_OBJECT_0 {
                return None;
            }
            let hwnd = FindWindowW(w!("Zed::Window"), w!("Quicker RS"));
            if !hwnd.is_null() {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                AllowSetForegroundWindow(pid);
                PostMessageW(hwnd, SHOW, 0, 0);
            }
            None
        }
    }

    pub fn ready(&self) {
        unsafe {
            SetEvent(self.0);
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn tray(hwnd: HWND, operation: u32) -> bool {
    unsafe {
        let mut icon = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uCallbackMessage: TRAY,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            hIcon: LoadIconW(GetModuleHandleW(null()), 1 as _),
            ..Default::default()
        };
        for (dst, unit) in icon.szTip.iter_mut().zip("Quicker RS".encode_utf16()) {
            *dst = unit;
        }
        Shell_NotifyIconW(operation, &icon) != 0
    }
}

fn menu(hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, MF_STRING, 1, w!("打开面板"));
        AppendMenuW(menu, MF_STRING, 2, w!("编辑配置文件"));
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, 3, w!("退出 Quicker RS"));
        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        match id {
            1 => send(Event::Show),
            2 => send(Event::Config),
            3 => send(Event::Quit),
            _ => {}
        }
    }
}

fn middle_pressed(data: LPARAM) -> bool {
    let mut raw = RAWINPUT::default();
    let mut len = size_of::<RAWINPUT>() as u32;
    unsafe {
        let read = GetRawInputData(
            data as _,
            RID_INPUT,
            (&mut raw as *mut RAWINPUT).cast(),
            &mut len,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        read != u32::MAX
            && raw.header.dwType == RIM_TYPEMOUSE
            && raw.data.mouse.Anonymous.Anonymous.usButtonFlags as u32 & RI_MOUSE_MIDDLE_BUTTON_DOWN
                != 0
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_HOTKEY if wp == 1 => {
            send(Event::Toggle);
            return 0;
        }
        SHOW => {
            send(Event::Show);
            return 0;
        }
        TRAY => {
            match lp as u32 {
                WM_LBUTTONUP => send(Event::Show),
                WM_RBUTTONUP => menu(hwnd),
                _ => {}
            }
            return 0;
        }
        WM_INPUT if middle_pressed(lp) => send(Event::Toggle),
        WM_ACTIVATE if wp & 0xffff == WA_INACTIVE as usize => send(Event::Blur),
        WM_CLOSE => {
            send(Event::Quit);
            return 0;
        }
        WM_NCDESTROY => unsafe {
            tray(hwnd, NIM_DELETE);
            RemoveWindowSubclass(hwnd, Some(subclass), 1);
        },
        other if Some(&other) == TASKBAR_CREATED.get() => {
            tray(hwnd, NIM_ADD);
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

pub struct Shell {
    pub hwnd: HWND,
    hotkey: Option<Chord>,
    middle: bool,
    has_tray: bool,
}

impl Shell {
    pub fn install(hwnd: HWND, tx: Sender<Event>) -> Result<Self, String> {
        let _ = EVENTS.set(tx);
        let _ = TASKBAR_CREATED.set(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
        if unsafe { SetWindowSubclass(hwnd, Some(subclass), 1, 0) } == 0 {
            return Err("无法接收 Windows 热键消息".into());
        }
        Ok(Self {
            hwnd,
            hotkey: None,
            middle: false,
            has_tray: tray(hwnd, NIM_ADD),
        })
    }

    pub fn bind(&mut self, config: &Config) -> Result<(), String> {
        let new_key = keys::parse(&config.hotkey)?;
        unsafe {
            if self.middle != config.middle_click {
                // 只观察原始鼠标消息，不拦截其他程序的中键。
                let device = RAWINPUTDEVICE {
                    usUsagePage: 1,
                    usUsage: 2,
                    dwFlags: if config.middle_click {
                        RIDEV_INPUTSINK
                    } else {
                        RIDEV_REMOVE
                    },
                    hwndTarget: if config.middle_click {
                        self.hwnd
                    } else {
                        null_mut()
                    },
                };
                if RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
                    return Err("鼠标中键注册失败".into());
                }
                self.middle = config.middle_click;
            }
            if self.hotkey != Some(new_key) {
                let register = |key: Chord| {
                    RegisterHotKey(self.hwnd, 1, key.modifiers | MOD_NOREPEAT, key.key as u32) != 0
                };
                if self.hotkey.is_some() {
                    UnregisterHotKey(self.hwnd, 1);
                }
                if !register(new_key) {
                    self.hotkey = self.hotkey.filter(|&old| register(old));
                    return Err(format!(
                        "{} 注册失败，请从托盘打开并修改配置",
                        config.hotkey
                    ));
                }
                self.hotkey = Some(new_key);
            }
        }
        if !self.has_tray {
            self.has_tray = tray(self.hwnd, NIM_ADD);
        }
        if !self.has_tray {
            return Err("托盘图标不可用，可再次启动程序呼出面板".into());
        }
        Ok(())
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        unsafe {
            UnregisterHotKey(self.hwnd, 1);
            tray(self.hwnd, NIM_DELETE);
            RemoveWindowSubclass(self.hwnd, Some(subclass), 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_registers_dispatches_and_releases() {
        // 只给自己的隐藏窗口投递 WM_HOTKEY，不向正在使用的桌面模拟按键。
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                w!("STATIC"),
                null(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!hwnd.is_null());
            let (tx, rx) = async_channel::unbounded();
            let mut shell = Shell::install(hwnd, tx).unwrap();
            shell.has_tray = true; // 无 Explorer 的测试环境也可测试热键。
            let mut cfg = Config::parse(crate::config::DEFAULT).unwrap();
            cfg.hotkey = "Ctrl+Shift+F23".into();
            shell.bind(&cfg).unwrap();
            assert_eq!(
                RegisterHotKey(hwnd, 2, MOD_CONTROL | MOD_SHIFT, VK_F23 as u32),
                0
            );
            SendMessageW(hwnd, WM_HOTKEY, 1, 0);
            assert!(matches!(rx.try_recv(), Ok(Event::Toggle)));
            drop(shell);
            assert_ne!(
                RegisterHotKey(hwnd, 2, MOD_CONTROL | MOD_SHIFT, VK_F23 as u32),
                0
            );
            UnregisterHotKey(hwnd, 2);
            DestroyWindow(hwnd);
        }
    }
}
