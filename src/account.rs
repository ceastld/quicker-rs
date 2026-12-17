//! 账号窗口独立于普通动作编辑器。密码只在点击登录时从原生密码框读取。
use crate::{
    desktop::wide,
    next::{self, Auth, Login, Request, Snapshot},
};
use std::ptr::null;
use windows_sys::{
    Win32::{Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*},
    core::w,
};
use zeroize::Zeroizing;

const ADDRESS: i32 = 201;
const PASSWORD_MODE: i32 = 202;
const TOKEN_MODE: i32 = 203;
const USERNAME: i32 = 205;
const SECRET: i32 = 207;
const REMEMBER: i32 = 208;
const SIGN_OUT: i32 = 216;
const SWITCH: i32 = 217;

fn text(hwnd: HWND, id: i32, limit: usize) -> Zeroizing<String> {
    let mut buf = Zeroizing::new(vec![0u16; limit + 2]);
    let n = unsafe { GetDlgItemTextW(hwnd, id, buf.as_mut_ptr(), buf.len() as i32) };
    Zeroizing::new(String::from_utf16_lossy(&buf[..n as usize]))
}

fn checked(hwnd: HWND, id: i32) -> bool {
    unsafe { SendDlgItemMessageW(hwnd, id, BM_GETCHECK, 0, 0) == 1 }
}

fn mode(hwnd: HWND, token: bool) {
    unsafe {
        SetDlgItemTextW(hwnd, SECRET, w!(""));
        for id in [204, USERNAME] {
            ShowWindow(GetDlgItem(hwnd, id), if token { SW_HIDE } else { SW_SHOW });
        }
        ShowWindow(GetDlgItem(hwnd, 209), if token { SW_SHOW } else { SW_HIDE });
        SetDlgItemTextW(
            hwnd,
            206,
            if token {
                w!("临时登录令牌")
            } else {
                w!("密码")
            },
        );
    }
}

fn credentials(hwnd: HWND) -> Result<Login, String> {
    let origin = next::validate_origin(&text(hwnd, ADDRESS, 512))?;
    let auth = if checked(hwnd, TOKEN_MODE) {
        let token = text(hwnd, SECRET, 8192);
        if token.trim().is_empty() || token.encode_utf16().count() > 8192 {
            return Err("请输入有效的临时登录令牌".into());
        }
        Auth::Token(token)
    } else {
        let username = text(hwnd, USERNAME, 256).trim().to_owned();
        let password = text(hwnd, SECRET, 1024);
        if username.is_empty() || username.encode_utf16().count() > 256 {
            return Err("请输入邮箱或用户名".into());
        }
        if password.is_empty() || password.encode_utf16().count() > 1024 {
            return Err("请输入有效的密码".into());
        }
        Auth::Password { username, password }
    };
    Ok(Login {
        origin,
        auth,
        remember: checked(hwnd, REMEMBER),
    })
}

struct SignIn<'a> {
    origin: &'a str,
    result: Option<Login>,
}

unsafe extern "system" fn login_dialog(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp);
            let state = &*(lp as *const SignIn);
            for url in [next::WEB, next::LOCAL] {
                SendDlgItemMessageW(hwnd, ADDRESS, CB_ADDSTRING, 0, wide(url).as_ptr() as isize);
            }
            SetDlgItemTextW(hwnd, ADDRESS, wide(state.origin).as_ptr());
            SendDlgItemMessageW(hwnd, PASSWORD_MODE, BM_SETCHECK, 1, 0);
            mode(hwnd, false);
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(GetDlgItem(hwnd, USERNAME));
            return 0;
        }
        if msg != WM_COMMAND {
            return 0;
        }
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SignIn;
        if state.is_null() {
            return 0;
        }
        match (wp & 0xffff) as i32 {
            PASSWORD_MODE | TOKEN_MODE => {
                mode(hwnd, checked(hwnd, TOKEN_MODE));
                return 1;
            }
            IDOK => match credentials(hwnd) {
                Ok(login) => (*state).result = Some(login),
                Err(message) => {
                    MessageBoxW(
                        hwnd,
                        wide(&message).as_ptr(),
                        w!("登录 Quicker"),
                        MB_ICONWARNING,
                    );
                    return 1;
                }
            },
            IDCANCEL => {}
            _ => return 0,
        }
        SetDlgItemTextW(hwnd, SECRET, w!(""));
        EndDialog(hwnd, 1);
        1
    }
}

fn last_sync(utc: &str) -> String {
    let Ok(time) = chrono::DateTime::parse_from_rfc3339(utc) else {
        return "未知".into();
    };
    let zone = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
    time.with_timezone(&zone)
        .format("%Y-%m-%d %H:%M:%S 北京时间")
        .to_string()
}

fn show_profile(hwnd: HWND, s: &Snapshot) {
    let (name, user) = s.user.as_ref().map_or(
        ("Quicker", "旧版缓存 · 登录后更新账号信息"),
        |u| {
            (
                if u.name.is_empty() {
                    "Quicker 用户"
                } else {
                    u.name.as_str()
                },
                u.username.as_str(),
            )
        },
    );
    let status = if s.remembered() {
        "已保存会话 · 刷新时核验登录状态"
    } else if s.connected() {
        "已登录 · 仅本次运行有效"
    } else {
        "离线缓存 · 登录后可刷新数据"
    };
    let info = format!("{}\r\n上次拉取  {}", s.summary(), last_sync(&s.synced_at));
    unsafe {
        for (id, value) in [
            (211, name),
            (212, user),
            (213, s.origin.as_str()),
            (214, status),
            (215, &info),
        ] {
            SetDlgItemTextW(hwnd, id, wide(value).as_ptr());
        }
        if !s.connected() {
            SetDlgItemTextW(hwnd, SIGN_OUT, w!("清除缓存"));
            ShowWindow(GetDlgItem(hwnd, SWITCH), SW_HIDE);
            SetDlgItemTextW(hwnd, IDOK, w!("重新登录"));
        }
    }
}

unsafe extern "system" fn profile_dialog(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            show_profile(hwnd, &*(lp as *const Snapshot));
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(GetDlgItem(hwnd, IDOK));
            return 0;
        }
        if msg != WM_COMMAND {
            return 0;
        }
        let command = (wp & 0xffff) as i32;
        match command {
            SIGN_OUT => {
                if MessageBoxW(
                    hwnd,
                    w!("确认退出并清除该账号的本机缓存？本地动作与绑定将保留。"),
                    w!("Quicker 账号"),
                    MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONQUESTION,
                ) != IDOK
                {
                    return 1;
                }
            }
            IDOK | SWITCH | IDCANCEL => {}
            _ => return 0,
        }
        EndDialog(hwnd, command as isize);
        1
    }
}

// DialogBoxParamW 同步运行，传入的 Snapshot 和 SignIn 生命周期覆盖整个回调过程。
pub fn open(owner: isize, prior: Option<&Snapshot>, refresh: bool) -> Result<Request, String> {
    let module = unsafe { GetModuleHandleW(null()) };
    if let Some(s) = prior {
        let choice = if refresh {
            IDOK
        } else {
            unsafe {
                DialogBoxParamW(
                    module,
                    210 as _,
                    owner as HWND,
                    Some(profile_dialog),
                    s as *const Snapshot as isize,
                ) as i32
            }
        };
        match choice {
            -1 => return Err("无法打开账号窗口".into()),
            SIGN_OUT => return Ok(Request::Clear),
            IDOK if s.connected() => return Ok(Request::Pull(Login::refresh(s))),
            IDOK | SWITCH => {}
            _ => return Ok(Request::Cancel),
        }
    }
    let mut form = SignIn {
        origin: prior.map_or(next::WEB, |s| s.origin.as_str()),
        result: None,
    };
    let result = unsafe {
        DialogBoxParamW(
            module,
            200 as _,
            owner as HWND,
            Some(login_dialog),
            (&mut form as *mut SignIn) as isize,
        )
    };
    if result == -1 {
        return Err("无法打开登录窗口".into());
    }
    Ok(form.result.map_or(Request::Cancel, Request::Pull))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn account_time_converts_to_beijing_once() {
        let expected = "2026-12-18 00:30:00 北京时间";
        assert_eq!(last_sync("2026-12-17T16:30:00.000Z"), expected);
        assert_eq!(last_sync("2026-12-18T00:30:00+08:00"), expected);
    }
}
