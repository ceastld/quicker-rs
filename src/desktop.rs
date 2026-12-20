use crate::{
    config::{Action, Kind},
    keys,
};
use std::{path::Path, ptr::null, ptr::null_mut, thread, time::Duration};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::Threading::*,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::ShellExecuteW, WindowsAndMessaging::*},
};

pub const WIDTH: i32 = 436;
pub const HEIGHT: i32 = 420;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn alert(message: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            wide("Quicker RS").as_ptr(),
            MB_ICONWARNING | MB_OK,
        );
    }
}

pub fn confirm_open(action: &Action) -> bool {
    let message = format!(
        "允许打开 Next 动作「{}」指定的目标？\n\n{}",
        action.name, action.value
    );
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(&message).as_ptr(),
            wide("Quicker RS · 确认目标").as_ptr(),
            MB_OKCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDOK
    }
}

#[derive(Clone, Default)]
pub struct Target {
    pub(crate) hwnd: isize,
    pub(crate) pid: u32,
    pub(crate) path: String,
    pub app: String,
}

fn pid(hwnd: HWND) -> u32 {
    let mut id = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut id);
    }
    id
}

impl Target {
    pub fn current() -> Self {
        Self::from_window(unsafe { GetForegroundWindow() })
    }
    pub(crate) fn at_point(point: POINT) -> Self {
        unsafe { Self::from_window(GetAncestor(WindowFromPoint(point), GA_ROOT)) }
    }
    fn from_window(hwnd: HWND) -> Self {
        unsafe {
            let pid = pid(hwnd);
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            let mut app = String::new();
            let mut path = String::new();
            if !process.is_null() {
                let mut buffer = [0; 1024];
                let mut len = buffer.len() as u32;
                if QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut len) != 0 {
                    path = String::from_utf16_lossy(&buffer[..len as usize]);
                    app = Path::new(&path)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into();
                }
                CloseHandle(process);
            }
            Self {
                hwnd: hwnd as isize,
                pid,
                path,
                app,
            }
        }
    }

    fn valid(&self) -> bool {
        self.pid != 0 && pid(self.hwnd as HWND) == self.pid
    }
    pub fn active(&self) -> bool {
        self.valid() && focused(self.hwnd as HWND)
    }

    pub fn owns(&self, window: HWND) -> bool {
        self.pid != 0 && self.pid == pid(window)
    }

    pub fn restore(&self) {
        if self.valid() {
            unsafe {
                SetForegroundWindow(self.hwnd as HWND);
            }
        }
    }

    pub fn run(&self, action: Action) -> Result<(), String> {
        let inputs = match action.kind {
            Kind::Open => return open(action.value.trim()),
            Kind::Text => keys::text(&action.value),
            Kind::Keys => keys::shortcut(keys::parse(&action.value)?),
            Kind::Flow => return Err("组合动作需要执行引擎".into()),
        };
        // 给 Windows 留出恢复焦点和释放呼出热键的时间。绝不强制释放用户按住的键。
        for _ in 0..75 {
            if !keys::modifiers_down() && self.active() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        if keys::modifiers_down() {
            return Err("修饰键仍按下，动作已取消".into());
        }
        if !self.valid() || unsafe { GetForegroundWindow() } != self.hwnd as HWND {
            return Err("原窗口已关闭或失去焦点，已取消输入".into());
        }
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        };
        if sent as usize != inputs.len() {
            return Err("Windows 拒绝输入，请检查目标窗口的权限".into());
        }
        Ok(())
    }
}

fn open(target: &str) -> Result<(), String> {
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            null(),
            wide(target).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result <= 32 {
        Err(format!("打开失败（Windows 代码 {result}）\n{target}"))
    } else {
        Ok(())
    }
}

fn origin(pos: i32, start: i32, end: i32, length: i32) -> i32 {
    (pos - length / 2).clamp(start, (end - length).max(start))
}

#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "HWND 是由系统验证的不透明句柄"
)]
pub fn show(hwnd: HWND) {
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info);
        let work = info.rcWork;
        let (mut dpi, mut y_dpi) = (96, 96);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut y_dpi);
        let scale = |v: i32| (v * dpi as i32 + 48) / 96;
        let (w, h) = (scale(WIDTH), scale(HEIGHT));
        let x = origin(pt.x, work.left, work.right, w);
        let y = origin(pt.y, work.top, work.bottom, h);
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
        SetForegroundWindow(hwnd);
    }
}

#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "HWND 是由系统验证的不透明句柄"
)]
pub fn visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd) != 0 }
}
pub fn focused(hwnd: HWND) -> bool {
    unsafe { GetForegroundWindow() == hwnd }
}
#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "HWND 是由系统验证的不透明句柄"
)]
pub fn hide(hwnd: HWND) {
    unsafe {
        ShowWindow(hwnd, SW_HIDE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clamps_to_work_area_on_secondary_display() {
        assert_eq!(origin(-3, -1920, 0, 436), -436);
        assert_eq!(origin(-1919, -1920, 0, 436), -1920);
        assert_eq!(origin(360, 0, 720, 420), 150);
        assert_eq!(origin(100, 0, 300, 420), 0);
    }

    #[test]
    fn refuses_input_without_an_original_window() {
        let action = crate::config::Config::parse(crate::config::DEFAULT)
            .unwrap()
            .actions
            .remove(0);
        assert_eq!(action.kind, Kind::Keys);
        assert!(Target::default().run(action).is_err());
    }
}
