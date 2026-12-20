//! 明确允许的桌面能力。组合动作不直接取得通用 Win32 调用入口。
use crate::desktop::{Target, wide};
use quicker_engine::{Error, Result, Value, Values};
use serde_json::json;
use std::{path::Path, ptr::null_mut, time::Instant};
use windows_sys::Win32::{
    System::{
        Com::{CoCreateGuid, CoTaskMemFree},
        Diagnostics::Debug::MessageBeep,
        SystemInformation::GetTickCount64,
    },
    UI::{Shell::*, WindowsAndMessaging::*},
};

fn folder(key: &str) -> Result<String> {
    let id = match key {
        "UserProfile" => FOLDERID_Profile,
        "Desktop" | "DesktopDirectory" => FOLDERID_Desktop,
        "ApplicationData" => FOLDERID_RoamingAppData,
        "LocalApplicationData" => FOLDERID_LocalAppData,
        "Downloads" => FOLDERID_Downloads,
        "MyDocuments" | "Personal" => FOLDERID_Documents,
        "MyMusic" => FOLDERID_Music,
        "MyPictures" => FOLDERID_Pictures,
        "MyVideos" => FOLDERID_Videos,
        "CommonApplicationData" => FOLDERID_ProgramData,
        "CommonDesktopDirectory" => FOLDERID_PublicDesktop,
        "CommonDocuments" => FOLDERID_PublicDocuments,
        "ProgramFiles" => FOLDERID_ProgramFiles,
        "ProgramFilesX86" => FOLDERID_ProgramFilesX86,
        "Programs" => FOLDERID_Programs,
        "System" => FOLDERID_System,
        "Windows" => FOLDERID_Windows,
        "Fonts" => FOLDERID_Fonts,
        "Favorites" => FOLDERID_Favorites,
        "StartMenu" => FOLDERID_StartMenu,
        "Recent" => FOLDERID_Recent,
        "SendTo" => FOLDERID_SendTo,
        "Startup" => FOLDERID_Startup,
        "Templates" => FOLDERID_Templates,
        _ => return Err(Error::step(format!("暂不支持系统目录 {key}"))),
    };
    unsafe {
        let mut ptr = null_mut();
        let hr = SHGetKnownFolderPath(&id, KF_FLAG_DONT_VERIFY as u32, null_mut(), &mut ptr);
        if ptr.is_null() {
            return Err(Error::step("系统未提供目录路径"));
        }
        let mut len = 0;
        if hr >= 0 {
            while *ptr.add(len) != 0 {
                len += 1
            }
        }
        let path = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
        CoTaskMemFree(ptr.cast());
        if hr < 0 {
            return Err(Error::step("无法取得系统目录"));
        }
        Ok(path)
    }
}

fn foreground(t: &Target, window: bool) -> Result<Value> {
    if !t.active() {
        return Err(Error::step("前台窗口已改变"));
    }
    target_info(t, window)
}

#[cfg(test)]
pub(crate) fn hidden_target_info(t: &Target, window: bool) -> Result<Value> {
    let hwnd = t.hwnd as _;
    if t.pid != std::process::id() || !t.owns(hwnd) || unsafe { IsWindowVisible(hwnd) } != 0 {
        return Err(Error::step("仅允许测试进程自己的隐藏窗口"));
    }
    target_info(t, window)
}

fn target_info(t: &Target, window: bool) -> Result<Value> {
    let name = Path::new(&t.app)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    let mut info = json!({"pid":t.pid,"procName":name,"path":t.path});
    if window {
        unsafe {
            let hwnd = t.hwnd as _;
            let mut title = vec![0; 32768];
            let n = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
            info["output"] = String::from_utf16_lossy(&title[..n as usize]).into();
            info["handle"] = (t.hwnd as i64).into();
            let mut class = [0; 256];
            let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            info["className"] = String::from_utf16_lossy(&class[..n as usize]).into();
            info["isVisible"] = (IsWindowVisible(hwnd) != 0).into();
            info["isTopmost"] =
                (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0).into();
            let mut rc = Default::default();
            if GetWindowRect(hwnd, &mut rc) != 0 {
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                info["rect"] = format!("{},{},{w},{h}", rc.left, rc.top).into();
                info["rectDict"] = json!({"x":rc.left,"y":rc.top,"width":w,"height":h,"left":rc.left,"right":rc.right,"top":rc.top,"bottom":rc.bottom});
            }
        }
    }
    Ok(info)
}
fn temporary(ext: &str) -> Result<String> {
    let ext = ext.trim_start_matches('.');
    if ext.len() > 32
        || !ext
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(Error::step("临时文件扩展名无效"));
    }
    let mut g = Default::default();
    if unsafe { CoCreateGuid(&mut g) } < 0 {
        return Err(Error::step("生成临时文件名失败"));
    }
    let bits = u64::from_be_bytes(g.data4);
    let mut path = std::env::temp_dir().join(format!(
        "{:08x}{:04x}{:04x}{bits:016x}",
        g.data1, g.data2, g.data3
    ));
    if !ext.is_empty() {
        path.set_extension(ext);
    }
    Ok(path.to_string_lossy().into_owned())
}

pub fn execute(runner: &str, p: &Values, target: &Target) -> Result<Values> {
    let s = |name: &str, default: &str| {
        p.get(name)
            .and_then(Value::as_str)
            .unwrap_or(default)
            .to_owned()
    };
    let result = match runner {
        "gentempfilepath" => json!({"filePath":temporary(&s("ext",""))?}),
        "getfolderpath" => json!({"path":folder(&s("folder","Desktop"))?}),
        "getwindowtitle" if s("which", "foreground") == "foreground" => foreground(target, true)?,
        "getactiveprocessinfo" => foreground(target, false)?,
        "getsysinfo" => unsafe {
            json!({"startupSeconds":GetTickCount64()/1000,
                "primaryScreenRes":format!("{}x{}",GetSystemMetrics(SM_CXSCREEN),GetSystemMetrics(SM_CYSCREEN)),
                "machineName":std::env::var("COMPUTERNAME").unwrap_or_default(),
                "isDebugging":false})
        },
        "getclipboardfiles" => {
            let start = Instant::now();
            let files: Vec<String> = clipboard_win::get_clipboard(clipboard_win::formats::FileList)
                .map_err(|_| Error::step("剪贴板没有可读取的文件列表"))?;
            json!({"output":files,"elapsedMs":start.elapsed().as_millis() as u64})
        }
        "playsound" if s("type", "LOCAL") == "LOCAL" => {
            let sound = match s("localsound", "info").as_str() {
                "warning" => MB_ICONWARNING,
                "wrong" => MB_ICONERROR,
                "info" | "succeed" => MB_ICONINFORMATION,
                _ => return Err(Error::step("仅支持信息、成功、警告和错误系统音")),
            };
            if unsafe { MessageBeep(sound) } == 0 {
                return Err(Error::step("播放系统提示音失败"));
            }
            json!({})
        }
        "msgbox" if s("operation", "default") == "default" => {
            let mut flags = match s("buttons", "OK").as_str() {
                "OK" => MB_OK,
                "OKCancel" => MB_OKCANCEL,
                "YesNo" => MB_YESNO,
                _ => return Err(Error::step("未知对话框按钮")),
            };
            flags |= match s("icon", "Information").as_str() {
                "Question" => MB_ICONQUESTION,
                "Warning" => MB_ICONWARNING,
                "Error" => MB_ICONERROR,
                "None" => 0,
                _ => MB_ICONINFORMATION,
            };
            if matches!(s("defaultbutton", "Yes").as_str(), "No" | "Cancel") {
                flags |= MB_DEFBUTTON2
            }
            let id = unsafe {
                MessageBoxW(
                    null_mut(),
                    wide(&s("message", "Hello.")).as_ptr(),
                    wide(&s("title", "Quicker RS")).as_ptr(),
                    flags | MB_SETFOREGROUND,
                )
            };
            let result = match id {
                IDOK => "OK",
                IDYES => "Yes",
                IDNO => "No",
                IDCANCEL => "Cancel",
                _ => return Err(Error::step("无法打开消息框")),
            };
            json!({"result":result,"okOrYes":matches!(id,IDOK|IDYES)})
        }
        _ => return Err(Error::step(format!("不支持此 {runner} 操作模式"))),
    };
    let Value::Object(map) = result else {
        unreachable!()
    };
    Ok(map)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_paths_and_safe_defaults() {
        let dir = folder("LocalApplicationData").unwrap();
        assert!(Path::new(&dir).is_absolute());
        let path = temporary(".txt").unwrap();
        assert!(path.ends_with(".txt") && !Path::new(&path).exists());
        assert!(temporary("../payload").is_err());
        assert!(foreground(&Target::default(), true).is_err());
        assert!(
            execute(
                "playsound",
                json!({"type":"EXTERN"}).as_object().unwrap(),
                &Target::default()
            )
            .is_err()
        );
    }
}
