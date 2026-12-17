use crate::{
    config::{Action, Kind},
    desktop::wide,
    next::{self, Login, Request, Snapshot},
};
use std::ptr::null;
use windows_sys::{
    Win32::{Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*},
    core::w,
};

pub enum Edit {
    Cancel,
    Save(Action),
    Delete,
}

pub struct Binding {
    pub id: String,
    pub bound: bool,
    pub source: String,
}

struct Dialog {
    initial: Option<Action>,
    binding: Option<Binding>,
    result: Edit,
}

const NAME: i32 = 101;
const KIND: i32 = 102;
const HINT: i32 = 103;
const VALUE: i32 = 104;
const APP: i32 = 105;
const ALIAS: i32 = 106;
const DELETE: i32 = 107;

fn read(hwnd: HWND, id: i32) -> String {
    let mut buf = [0u16; 4098];
    let len = unsafe { GetDlgItemTextW(hwnd, id, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..len as usize])
}

fn kind(hwnd: HWND) -> Kind {
    match unsafe { SendDlgItemMessageW(hwnd, KIND, CB_GETCURSEL, 0, 0) } {
        1 => Kind::Keys,
        2 => Kind::Text,
        _ => Kind::Open,
    }
}

fn hint(hwnd: HWND) {
    let label = match kind(hwnd) {
        Kind::Open => w!("程序、文件、目录或网址（不含命令行参数）"),
        Kind::Keys => w!("按键组合，例如 Ctrl+Shift+S"),
        Kind::Text => w!("输入到原窗口的文字（换行将发送回车）"),
    };
    unsafe {
        SetDlgItemTextW(hwnd, HINT, label);
    }
}

fn init(hwnd: HWND, dialog: &Dialog) {
    unsafe {
        for label in ["打开", "快捷键", "文本"] {
            SendDlgItemMessageW(hwnd, KIND, CB_ADDSTRING, 0, wide(label).as_ptr() as isize);
        }
        let mut selected = 0;
        if let Some(a) = &dialog.initial {
            SetWindowTextW(hwnd, w!("编辑动作 · Quicker RS"));
            selected = match a.kind {
                Kind::Open => 0,
                Kind::Keys => 1,
                Kind::Text => 2,
            };
            for (id, value) in [
                (NAME, &a.name),
                (VALUE, &a.value),
                (APP, &a.app),
                (ALIAS, &a.alias),
            ] {
                let value = value.replace("\r\n", "\n").replace('\n', "\r\n");
                SetDlgItemTextW(hwnd, id, wide(&value).as_ptr());
            }
        } else {
            ShowWindow(GetDlgItem(hwnd, DELETE), SW_HIDE);
        }
        if dialog.binding.is_none() {
            ShowWindow(GetDlgItem(hwnd, 109), SW_HIDE);
        }
        if let Some(Binding { id, bound, .. }) = &dialog.binding {
            SetWindowTextW(hwnd, w!("绑定本地动作 · 不修改 Quicker Next"));
            SetDlgItemTextW(hwnd, 108, wide(&format!("Next ID   {id}")).as_ptr());
            SetDlgItemTextW(hwnd, DELETE, w!("还原"));
            if !bound {
                ShowWindow(GetDlgItem(hwnd, DELETE), SW_HIDE);
            }
            windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(GetDlgItem(hwnd, APP), 0);
        }
        SendDlgItemMessageW(hwnd, KIND, CB_SETCURSEL, selected, 0);
        hint(hwnd);
        SetForegroundWindow(hwnd);
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    // DialogBoxParamW 同步运行。GWLP_USERDATA 仅在该调用期间指向当前线程的 Dialog。
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp);
            init(hwnd, &*(lp as *const Dialog));
            return 1;
        }
        if msg != WM_COMMAND {
            return 0;
        }
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Dialog;
        if state.is_null() {
            return 0;
        }
        match (wp & 0xffff) as i32 {
            KIND if (wp >> 16) as u32 == CBN_SELCHANGE => {
                hint(hwnd);
                return 1;
            }
            IDOK => {
                let mut a = Action {
                    name: read(hwnd, NAME).trim().into(),
                    kind: kind(hwnd),
                    value: read(hwnd, VALUE).replace("\r\n", "\n"),
                    app: read(hwnd, APP).trim().into(),
                    alias: read(hwnd, ALIAS).trim().into(),
                };
                if a.kind != Kind::Text {
                    a.value = a.value.trim().into();
                }
                if let Err(error) = a.validate() {
                    MessageBoxW(
                        hwnd,
                        wide(&error).as_ptr(),
                        w!("请检查动作"),
                        MB_ICONWARNING,
                    );
                    return 1;
                }
                (*state).result = Edit::Save(a);
            }
            109 => {
                if let Some(binding) = &(*state).binding {
                    let value = wide(&binding.source.replace("\r\n", "\n").replace('\n', "\r\n"));
                    DialogBoxParamW(
                        GetModuleHandleW(null()),
                        300 as _,
                        hwnd,
                        Some(view_source),
                        value.as_ptr() as isize,
                    );
                }
                return 1;
            }
            DELETE => {
                let question = if (*state).binding.is_some() {
                    w!("移除本地绑定，恢复为 Next 原动作？")
                } else {
                    w!("确认删除这个动作？")
                };
                if MessageBoxW(
                    hwnd,
                    question,
                    w!("Quicker RS"),
                    MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONQUESTION,
                ) != IDOK
                {
                    return 1;
                }
                (*state).result = Edit::Delete;
            }
            IDCANCEL => {}
            _ => return 0,
        }
        EndDialog(hwnd, 1);
        1
    }
}

unsafe extern "system" fn view_source(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            SetDlgItemTextW(hwnd, 301, lp as *const u16);
            return 1;
        }
        if msg == WM_COMMAND && matches!((wp & 0xffff) as i32, IDOK | IDCANCEL) {
            EndDialog(hwnd, 1);
            return 1;
        }
        0
    }
}

pub fn edit(
    initial: Option<Action>,
    owner: isize,
    binding: Option<Binding>,
) -> Result<Edit, String> {
    let mut dialog = Dialog {
        binding,
        initial,
        result: Edit::Cancel,
    };
    let status = unsafe {
        DialogBoxParamW(
            GetModuleHandleW(null()),
            100 as _,
            owner as HWND,
            Some(procedure),
            (&mut dialog as *mut Dialog) as isize,
        )
    };
    if status == -1 {
        return Err(format!(
            "无法打开编辑器 · {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(dialog.result)
}

struct NextDialog<'a> {
    prior: Option<&'a Snapshot>,
    result: Request,
}

unsafe extern "system" fn next_procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp);
            let prior = (*(lp as *const NextDialog)).prior;
            for url in [next::LOCAL, next::WEB] {
                SendDlgItemMessageW(hwnd, 201, CB_ADDSTRING, 0, wide(url).as_ptr() as isize);
            }
            let origin = prior.map_or(next::LOCAL, |s| &s.origin);
            SetDlgItemTextW(hwnd, 201, wide(origin).as_ptr());
            if let Some(s) = prior {
                let timestamp = s
                    .synced_at
                    .split('.')
                    .next()
                    .unwrap_or("")
                    .replace('T', " ");
                let status = format!("{}\r\n上次拉取  {timestamp} UTC", s.summary());
                SetDlgItemTextW(hwnd, 205, wide(&status).as_ptr());
                if s.connected() {
                    SetDlgItemTextW(
                        hwnd,
                        202,
                        w!("临时登录令牌（留空复用当前地址的已保存会话）"),
                    );
                    SendDlgItemMessageW(hwnd, 204, BM_SETCHECK, 1, 0);
                }
            } else {
                SetDlgItemTextW(
                    hwnd,
                    205,
                    w!("本机服务需先启动 Quicker Next，也可以从下拉列表选择线上工作台。"),
                );
                ShowWindow(GetDlgItem(hwnd, 206), SW_HIDE);
            }
            return 1;
        }
        if msg != WM_COMMAND {
            return 0;
        }
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut NextDialog;
        if state.is_null() {
            return 0;
        }
        match (wp & 0xffff) as i32 {
            IDOK => {
                let mut buf = [0u16; 8194];
                let n = GetDlgItemTextW(hwnd, 203, buf.as_mut_ptr(), buf.len() as i32);
                let token = String::from_utf16_lossy(&buf[..n as usize]);
                buf.fill(0);
                let origin = match next::validate_origin(&read(hwnd, 201)) {
                    Ok(origin) => origin,
                    Err(err) => {
                        MessageBoxW(hwnd, wide(&err).as_ptr(), w!("工作台地址"), MB_ICONWARNING);
                        return 1;
                    }
                };
                let reuse = (*state)
                    .prior
                    .is_some_and(|s| s.connected() && s.origin == origin);
                if (token.trim().is_empty() && !reuse) || n > 8192 {
                    MessageBoxW(
                        hwnd,
                        w!("请输入有效的临时登录令牌。"),
                        w!("Quicker Next"),
                        MB_ICONWARNING,
                    );
                    return 1;
                }
                let remember = SendDlgItemMessageW(hwnd, 204, BM_GETCHECK, 0, 0) == 1;
                (*state).result = Request::Pull(Login {
                    origin,
                    token,
                    remember,
                });
            }
            206 => {
                if MessageBoxW(
                    hwnd,
                    w!("清除本机 Next 缓存和登录会话？本地动作与绑定将保留。"),
                    w!("Quicker Next"),
                    MB_OKCANCEL | MB_DEFBUTTON2,
                ) != IDOK
                {
                    return 1;
                }
                (*state).result = Request::Clear;
            }
            IDCANCEL => {}
            _ => return 0,
        }
        EndDialog(hwnd, 1);
        1
    }
}

pub fn next_request(owner: isize, prior: Option<&Snapshot>) -> Result<Request, String> {
    let mut dialog = NextDialog {
        prior,
        result: Request::Cancel,
    };
    let status = unsafe {
        DialogBoxParamW(
            GetModuleHandleW(null()),
            200 as _,
            owner as HWND,
            Some(next_procedure),
            (&mut dialog as *mut NextDialog) as isize,
        )
    };
    if status == -1 {
        return Err("无法打开 Quicker Next 登录窗口".into());
    }
    Ok(dialog.result)
}
