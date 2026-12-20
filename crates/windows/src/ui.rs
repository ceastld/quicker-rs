use windows_sys::Win32::UI::Controls::{EM_SETCUEBANNER, EM_SETLIMITTEXT};
// Windows 消息回调只转发命令。应用状态由主消息循环独占。
use quicker_windows::desktop::wide;
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::Dialogs::*, Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub const TRAY: u32 = WM_APP + 20;
pub const COMMAND: u32 = WM_APP + 21;
pub const READY: u32 = WM_APP + 22;
pub const MANAGE: usize = 500;
pub const EXIT: usize = 501;
pub const PICK: usize = 502;
pub const STUDIO: usize = 503;
pub const ACCOUNT: usize = 402;
pub const SYNC: usize = 403;
pub const FILE: usize = 405;
pub const SAVE: usize = 412;
pub const REMOVE: usize = 413;
pub const RELOAD: usize = 414;
pub const PAUSE: usize = 415;
pub const CLEAR: usize = 417;

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => 1,
            WM_CLOSE => {
                ShowWindow(hwnd, SW_HIDE);
                1
            }
            WM_COMMAND => {
                PostMessageW(hwnd, COMMAND, w, l);
                1
            }
            WM_ENDSESSION if w != 0 => {
                PostQuitMessage(0);
                1
            }
            _ => 0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Ui(pub HWND);
impl Ui {
    pub fn create(name: &str) -> Result<Self, String> {
        unsafe {
            let hwnd = CreateDialogParamW(
                GetModuleHandleW(null()),
                400 as _,
                null_mut(),
                Some(dialog),
                0,
            );
            if hwnd.is_null() {
                return Err(format!("无法创建执行器管理窗口 · {}", GetLastError()));
            }
            let ui = Self(hwnd);
            SetWindowTextW(hwnd, wide(name).as_ptr());
            let icon = LoadIconW(GetModuleHandleW(null()), 1 as _);
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, icon as _);
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, icon as _);
            for s in [
                "Ctrl+Alt+F9",
                "Ctrl+Alt+Q",
                "Ctrl+Alt+K",
                "Ctrl+Shift+Space",
                "Ctrl+Alt+Middle",
                "Middle",
                "X1",
                "X2",
                "Shift+X1",
                "Ctrl+WheelUp",
                "Ctrl+WheelDown",
                "Right:UD",
                "Middle:DR",
                "X2:Double",
                "Right:Hold",
            ] {
                SendDlgItemMessageW(hwnd, 409, CB_ADDSTRING, 0, wide(s).as_ptr() as _);
            }
            for id in [404, 410, 411] {
                SendDlgItemMessageW(hwnd, id, EM_SETLIMITTEXT, 2048, 0);
            }
            ui.set(409, "Ctrl+Alt+K");
            SendDlgItemMessageW(
                hwnd,
                404,
                EM_SETCUEBANNER,
                0,
                wide("搜索名称或动作 ID").as_ptr() as _,
            );
            Ok(ui)
        }
    }
    pub fn hide(self) {
        unsafe {
            ShowWindow(self.0, SW_HIDE);
        }
    }
    pub fn set(self, id: i32, value: &str) {
        unsafe {
            SetDlgItemTextW(self.0, id, wide(value).as_ptr());
        }
    }
    pub fn text(self, id: i32) -> String {
        let mut b = [0; 4096];
        let n = unsafe { GetDlgItemTextW(self.0, id, b.as_mut_ptr(), b.len() as i32) };
        String::from_utf16_lossy(&b[..n as usize])
    }
    pub fn index(self, id: i32) -> Option<usize> {
        usize::try_from(unsafe { SendDlgItemMessageW(self.0, id, LB_GETCURSEL, 0, 0) }).ok()
    }
    pub fn select(self, id: i32, i: Option<usize>) {
        unsafe {
            SendDlgItemMessageW(self.0, id, LB_SETCURSEL, i.unwrap_or(usize::MAX), 0);
        }
    }
    pub fn list(self, id: i32, items: impl IntoIterator<Item = String>) {
        unsafe {
            let list = GetDlgItem(self.0, id);
            SendMessageW(list, WM_SETREDRAW, 0, 0);
            SendMessageW(list, LB_RESETCONTENT, 0, 0);
            for text in items {
                SendMessageW(list, LB_ADDSTRING, 0, wide(&text).as_ptr() as _);
            }
            SendMessageW(list, WM_SETREDRAW, 1, 0);
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(list, null(), 1);
        }
    }
    pub fn tray(self, op: u32, paused: bool) -> bool {
        unsafe {
            let mut icon = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.0,
                uID: 1,
                uCallbackMessage: TRAY,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                hIcon: LoadIconW(GetModuleHandleW(null()), 1 as _),
                ..Default::default()
            };
            let tip = if paused {
                "Quicker RS · 触发已暂停"
            } else {
                "Quicker RS · 常驻执行器"
            };
            for (dst, u) in icon.szTip.iter_mut().zip(tip.encode_utf16()) {
                *dst = u
            }
            Shell_NotifyIconW(op, &icon) != 0
        }
    }
    pub fn status(self, text: &str) {
        self.set(416, text);
    }
    pub fn error(self, text: &str) {
        self.status(text);
        if unsafe { IsWindowVisible(self.0) } == 0 {
            // 通知只提示错误，不把可能包含动作参数的正文显示在锁屏上。
            self.balloon("动作或绑定出错，点击托盘图标查看详情。");
        }
    }
    pub fn balloon(self, text: &str) {
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.0,
            uID: 1,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..Default::default()
        };
        for (dst, u) in d.szInfoTitle.iter_mut().zip("Quicker RS".encode_utf16()) {
            *dst = u
        }
        for (dst, u) in d.szInfo.iter_mut().take(255).zip(text.encode_utf16()) {
            *dst = u
        }
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }
    pub fn menu(self, paused: bool) -> usize {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return 0;
            }
            for (key, label) in [
                (PICK, "快捷动作面板"),
                (STUDIO, "打开动作设计器"),
                (MANAGE, "管理动作与触发"),
                (SYNC, "拉取 Next 动作"),
                (RELOAD, "重载配置与本地动作"),
                (
                    PAUSE,
                    if paused {
                        "恢复触发"
                    } else {
                        "暂停触发"
                    },
                ),
                (EXIT, "退出执行器"),
            ] {
                AppendMenuW(menu, MF_STRING, key, wide(label).as_ptr());
            }
            let mut pt = POINT::default();
            GetCursorPos(&mut pt);
            SetForegroundWindow(self.0);
            let id = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                self.0,
                null(),
            );
            DestroyMenu(menu);
            PostMessageW(self.0, WM_NULL, 0, 0);
            id as usize
        }
    }
    pub fn file(self) -> Option<String> {
        let mut buf = [0u16; 32768];
        let mut open = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: self.0,
            lpstrFilter: w!("Quicker 动作 JSON\0*.json\0"),
            lpstrFile: buf.as_mut_ptr(),
            nMaxFile: buf.len() as u32,
            Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST,
            ..Default::default()
        };
        (unsafe { GetOpenFileNameW(&mut open) } != 0).then(|| {
            String::from_utf16_lossy(&buf[..buf.iter().position(|x| *x == 0).unwrap_or(buf.len())])
        })
    }
}
