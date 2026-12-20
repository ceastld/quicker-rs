//! Windows 原生交互步骤。窗口由当前动作创建，只有确认后才向引擎返回改动。
use crate::desktop::{Target, wide};
use chrono::{DateTime, NaiveDate, NaiveDateTime};
use quicker_engine::{Error, Result, Value, Values};
use regex::Regex;
use serde_json::json;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    path::Path,
    ptr::{null, null_mut},
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
    System::{Com::*, LibraryLoader::GetModuleHandleW},
    UI::{
        Controls::{Dialogs::*, EM_GETSEL, EM_LIMITTEXT, EM_REPLACESEL, EM_SCROLLCARET, EM_SETSEL},
        Input::KeyboardAndMouse::EnableWindow,
        Shell::*,
        WindowsAndMessaging::*,
    },
};

const NOTE: i32 = 610;
const EDIT: i32 = 611;
const LIST: i32 = 612;
const MULTI: i32 = 613;
const MORE: i32 = 614;

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Array(items) => items.iter().map(text).collect::<Vec<_>>().join("\r\n"),
        _ => v.to_string(),
    }
}
fn s(p: &Values, key: &str, default: &str) -> String {
    p.get(key)
        .filter(|v| !v.is_null())
        .map(text)
        .unwrap_or_else(|| default.to_string())
}
fn flag(p: &Values, key: &str, default: bool) -> bool {
    p.get(key).map_or(default, |v| {
        matches!(text(v).trim().to_ascii_lowercase().as_str(), "true" | "1")
    })
}
fn finish(op: &str, p: &Values, v: Value) -> Result<Values> {
    if let Value::Object(mut result) = v {
        result.entry("isSuccess").or_insert(Value::Bool(true));
        return Ok(result);
    }
    let stop = if op == "select" {
        flag(p, "stopifcancel", true)
    } else {
        flag(p, "stopiffail", op != "managelist")
    };
    if stop {
        return Err(Error::step("用户取消了操作"));
    }
    Ok(Values::from_iter([("isSuccess".into(), false.into())]))
}
pub(crate) fn execute(runner: &str, p: &Values, target: &Target) -> Result<Values> {
    let result = match runner {
        "userinput" => input(p, null_mut()),
        "select" => select(p),
        "showtext" => show_text(p),
        "selectfile" => select_file(p),
        "selectfolder" => select_folder(p),
        "textselecttools" => text_selection(p),
        "managelist" => manage(p),
        "showmenu" => show_menu(p),
        "form" => form(p),
        _ => Err(Error::step(format!("未知交互步骤 {runner}"))),
    }?;
    if match runner {
        "userinput" | "form" => flag(p, "restorefocus", runner == "userinput"),
        "select" => flag(p, "restoreforeground", true),
        _ => false,
    } {
        target.restore()
    }
    finish(runner, p, result)
}

fn set(hwnd: HWND, id: i32, value: &str) {
    unsafe {
        let v = wide(&value.replace("\r\n", "\n").replace('\n', "\r\n"));
        if id == 0 {
            SetWindowTextW(hwnd, v.as_ptr());
        } else {
            SetDlgItemTextW(hwnd, id, v.as_ptr());
        }
    }
}
fn read(hwnd: HWND, id: i32) -> String {
    unsafe {
        let control = GetDlgItem(hwnd, id);
        let mut buf = vec![0; GetWindowTextLengthW(control) as usize + 1];
        let n = GetWindowTextW(control, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n as usize])
    }
}
fn visible(hwnd: HWND, id: i32, show: bool) {
    unsafe {
        ShowWindow(GetDlgItem(hwnd, id), if show { SW_SHOWNA } else { SW_HIDE });
    }
}
fn send(hwnd: HWND, id: i32, msg: u32, w: usize, l: isize) -> isize {
    unsafe { SendDlgItemMessageW(hwnd, id, msg, w, l) }
}
fn warn(hwnd: HWND, message: &str) {
    unsafe {
        MessageBoxW(
            hwnd,
            wide(message).as_ptr(),
            wide("请检查输入").as_ptr(),
            MB_OK | MB_ICONWARNING,
        );
    }
}
fn place(hwnd: HWND, p: &Values, id: usize) {
    unsafe {
        let pos = s(
            p,
            "winlocation",
            if id == 602 {
                "WithMouse1"
            } else {
                "CenterScreen"
            },
        );
        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        let mut rc = RECT::default();
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        if GetWindowRect(hwnd, &mut rc) == 0
            || GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut info) == 0
        {
            return;
        }
        let a = info.rcWork;
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        let x = match pos.as_str() {
            "WithMouse1" => pt.x - w / 2,
            "WithMouse2" => pt.x,
            "LeftCenter" | "TopLeft" | "BottomLeft" => a.left,
            "RightCenter" | "TopRight" | "BottomRight" => a.right - w,
            _ => (a.left + a.right - w) / 2,
        };
        let y = match pos.as_str() {
            "WithMouse1" => pt.y - h / 2,
            "WithMouse2" => pt.y,
            _ if pos.starts_with("Top") => a.top,
            _ if pos.starts_with("Bottom") => a.bottom - h,
            _ => (a.top + a.bottom - h) / 2,
        };
        let z = if flag(p, "topmost", id == 602) {
            HWND_TOPMOST
        } else {
            HWND_TOP
        };
        SetWindowPos(
            hwnd,
            z,
            x.clamp(a.left, (a.right - w).max(a.left)),
            y.clamp(a.top, (a.bottom - h).max(a.top)),
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        );
        if id == 603 && matches!(pos.as_str(), "FullScreen" | "Maximized") {
            ShowWindow(hwnd, SW_MAXIMIZE);
        }
    }
}

// DialogBoxParamW 的同步调用持有闭包。控件更新或子对话框可能重入，嵌套通知交给 DefDlgProc。
#[derive(Clone, Copy)]
enum Event {
    Init,
    Command(i32, u32),
    Close,
    Timer,
    Resize,
}
type Reply = Result<Option<Value>>;
struct Dialog<'a> {
    handler: &'a mut dyn FnMut(HWND, Event) -> Reply,
    result: Option<Result<Value>>,
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        let event = match msg {
            WM_INITDIALOG => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp);
                Event::Init
            }
            WM_COMMAND if wp & 0xffff == IDCANCEL as usize => Event::Close,
            WM_COMMAND => Event::Command((wp & 0xffff) as i32, (wp >> 16) as u32),
            WM_CLOSE => Event::Close,
            WM_TIMER => Event::Timer,
            WM_SIZE if wp != SIZE_MINIMIZED as usize => Event::Resize,
            _ => return 0,
        };
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<Dialog>;
        if ptr.is_null() {
            return 0;
        }
        let Ok(mut state) = (*ptr).try_borrow_mut() else {
            return 0;
        };
        match (state.handler)(hwnd, event) {
            Ok(None) => {}
            result => {
                state.result = Some(result.map(Option::unwrap_or_default));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                EndDialog(hwnd, 1);
            }
        }
        1
    }
}
fn dialog(
    id: usize,
    owner: HWND,
    p: &Values,
    mut handler: impl FnMut(HWND, Event) -> Reply,
) -> Result<Value> {
    let mut callback = |hwnd, event| {
        if let Event::Init = event {
            place(hwnd, p, id);
            send(hwnd, EDIT, EM_LIMITTEXT, 8 * 1024 * 1024, 0);
        }
        if matches!(event, Event::Close) && id != 603 {
            return Ok(Some(Value::Null));
        }
        handler(hwnd, event)
    };
    let state = RefCell::new(Dialog {
        handler: &mut callback,
        result: None,
    });
    let status = unsafe {
        DialogBoxParamW(
            GetModuleHandleW(null()),
            id as _,
            owner,
            Some(procedure),
            &state as *const _ as isize,
        )
    };
    if status < 0 {
        return Err(Error::step(format!(
            "创建交互窗口失败：{}",
            std::io::Error::last_os_error()
        )));
    }
    state
        .into_inner()
        .result
        .unwrap_or_else(|| Err(Error::step("对话框已意外关闭")))
}
fn check_date(v: &str) -> bool {
    DateTime::parse_from_rfc3339(v).is_ok()
        || [
            "%Y-%m-%d %H:%M:%S%.f",
            "%Y-%m-%dT%H:%M:%S%.f",
            "%Y-%m-%d %H:%M",
            "%Y/%m/%d %H:%M:%S",
        ]
        .iter()
        .any(|f| NaiveDateTime::parse_from_str(v, f).is_ok())
        || ["%Y-%m-%d", "%Y/%m/%d"]
            .iter()
            .any(|f| NaiveDate::parse_from_str(v, f).is_ok())
}
fn number(v: &str) -> Result<Value> {
    v.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .map(Value::from)
        .ok_or_else(|| Error::step("请输入有效的数字"))
}
fn input_value(kind: &str, v: &str, required: bool, pattern: Option<&Regex>) -> Result<Value> {
    if required && v.trim().is_empty() {
        return Err(Error::step("此项必填"));
    }
    if pattern.is_some_and(|r| !r.is_match(v)) {
        return Err(Error::step("内容不符合指定格式"));
    }
    let mut out =
        json!({"textValue":v,"numberValue":0,"datetimeValue":null,"isEmpty":v.is_empty()});
    if !v.is_empty() {
        match kind {
            "number" => out["numberValue"] = number(v)?,
            "date_time" if check_date(v.trim()) => out["datetimeValue"] = v.trim().into(),
            "date_time" => return Err(Error::step("请输入有效日期，例如 2026-01-31 12:00:00")),
            _ => {}
        }
    }
    Ok(out)
}
fn input(p: &Values, owner: HWND) -> Result<Value> {
    let kind = s(p, "type", "text");
    if !matches!(kind.as_str(), "text" | "multiline" | "number" | "date_time") {
        return Err(Error::step("不支持该输入类型"));
    }
    let pattern = s(p, "pattern", "");
    let re = if pattern.is_empty() {
        None
    } else {
        Some(Regex::new(&pattern).map_err(|e| Error::step(format!("验证表达式有误：{e}")))?)
    };
    dialog(
        if kind == "multiline" { 601 } else { 600 },
        owner,
        p,
        |h, event| {
            match event {
                Event::Init => {
                    set(h, NOTE, &s(p, "prompt", "请输入内容"));
                    set(h, EDIT, &s(p, "defaultvalue", ""));
                    send(h, EDIT, EM_SETSEL, 0, -1);
                }
                Event::Command(IDOK, _) => match input_value(
                    &kind,
                    &read(h, EDIT),
                    flag(p, "isrequired", false),
                    re.as_ref(),
                ) {
                    Ok(v) => return Ok(Some(v)),
                    Err(err) => warn(h, &err.message),
                },
                _ => {}
            }
            Ok(None)
        },
    )
}

fn file_filter(filter: &str) -> Result<Vec<u16>> {
    if filter.is_empty() {
        return Ok(wide("所有文件\0*.*\0"));
    }
    if filter.contains('\0')
        || !filter.split('|').count().is_multiple_of(2)
        || filter.split('|').any(|v| v.trim().is_empty())
    {
        return Err(Error::step(
            "筛选器需成对填写类型和扩展名，例如 文本文件|*.txt",
        ));
    }
    Ok(wide(&(filter.replace('|', "\0") + "\0")))
}
fn file_paths(buf: &[u16], multi: bool) -> Result<Value> {
    let mut parts = buf
        .split(|&c| c == 0)
        .take_while(|v| !v.is_empty())
        .map(String::from_utf16_lossy);
    let first = parts
        .next()
        .ok_or_else(|| Error::step("文件对话框没有返回路径"))?;
    let mut paths = Vec::new();
    if multi {
        paths.extend(parts.map(|name| Path::new(&first).join(name).to_string_lossy().into_owned()));
    }
    if paths.is_empty() {
        paths.push(first)
    }
    Ok(json!({"path":paths[0],"pathList":paths}))
}
fn select_file(p: &Values) -> Result<Value> {
    let kind = s(p, "type", "openFile");
    let mode = match kind.as_str() {
        "openFile" => OFN_FILEMUSTEXIST,
        "openMultiFile" => OFN_FILEMUSTEXIST | OFN_ALLOWMULTISELECT,
        "saveFile" => OFN_OVERWRITEPROMPT | OFN_NOTESTFILECREATE,
        _ => return Err(Error::step("文件选择类型无效")),
    };
    let filter = file_filter(&s(p, "filter", "文本文件|*.txt|所有文件|*.*"))?;
    let title = wide(&s(p, "title", ""));
    let dir = wide(&s(p, "initdir", ""));
    let ext = wide(s(p, "defaultext", ".txt").trim_start_matches('.'));
    let init = wide(&s(p, "initfilename", ""));
    let mut buffer = vec![0; 262144];
    if init.len() > 32768 {
        return Err(Error::step("初始文件名过长"));
    }
    buffer[..init.len()].copy_from_slice(&init);
    let mut config = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as _,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as _,
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrInitialDir: dir.as_ptr(),
        lpstrDefExt: ext.as_ptr(),
        lpstrTitle: if title.len() == 1 {
            null()
        } else {
            title.as_ptr()
        },
        Flags: OFN_EXPLORER
            | OFN_HIDEREADONLY
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_ENABLESIZING
            | mode,
        ..Default::default()
    };
    let ok = unsafe {
        if kind == "saveFile" {
            GetSaveFileNameW(&mut config)
        } else {
            GetOpenFileNameW(&mut config)
        }
    };
    if ok == 0 {
        let code = unsafe { CommDlgExtendedError() };
        if code != 0 {
            return Err(Error::step(format!("文件对话框错误 0x{code:X}")));
        }
        return Ok(Value::Null);
    }
    file_paths(&buffer, kind == "openMultiFile")
}
unsafe extern "system" fn folder_init(h: HWND, msg: u32, _: LPARAM, path: LPARAM) -> i32 {
    if msg == BFFM_INITIALIZED && path != 0 {
        unsafe {
            SendMessageW(h, BFFM_SETSELECTIONW, 1, path);
        }
    }
    0
}
fn select_folder(p: &Values) -> Result<Value> {
    let title = wide(&s(p, "prompt", "请选择文件夹"));
    let dir = wide(&s(p, "initdir", ""));
    // Shell 树形选择窗口需要 STA，调用者可能已初始化为 MTA。
    thread::Builder::new().name("quicker-folder".into()).spawn(move||unsafe{
        if CoInitializeEx(null(),COINIT_APARTMENTTHREADED as u32)<0{return Err(Error::step("无法初始化文件夹选择器"))}
        let mut display=[0;260];
        let info=BROWSEINFOW{
            pszDisplayName:display.as_mut_ptr(),
            lpszTitle:title.as_ptr(),
            ulFlags:BIF_RETURNONLYFSDIRS|BIF_NEWDIALOGSTYLE|BIF_EDITBOX,
            lpfn:Some(folder_init),lParam:if dir.len()>1{dir.as_ptr() as _}else{0},..Default::default()
        };
        let pidl=SHBrowseForFolderW(&info);
        let mut path=vec![0;32768];
        let canceled=pidl.is_null();
        let success=!canceled && SHGetPathFromIDListEx(pidl,path.as_mut_ptr(),path.len() as _,0)!=0;
        CoTaskMemFree(pidl.cast());
        CoUninitialize();
        if canceled{return Ok(Value::Null)}
        if !success{return Err(Error::step("所选位置不是本地或网络文件夹"))}
        Ok(json!({"path":String::from_utf16_lossy(path.split(|&v|v==0).next().unwrap_or_default())}))
    }).map_err(|e|Error::step(e.to_string()))?.join().map_err(|_|Error::step("文件夹窗口异常退出"))?
}

fn prop<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    let map = v.as_object()?;
    keys.iter().find_map(|k| {
        map.iter()
            .find(|(a, _)| a.eq_ignore_ascii_case(k))
            .map(|(_, v)| v)
    })
}
fn field(v: &Value, keys: &[&str]) -> String {
    prop(v, keys).map(text).unwrap_or_default()
}
fn rows(v: &Value) -> Vec<Value> {
    if let Some(a) = v.as_array() {
        return a.clone();
    }
    let t = text(v);
    if t.trim_start().starts_with('[')
        && let Ok(items) = serde_json::from_str::<Vec<Value>>(&t)
    {
        return items;
    }
    t.lines()
        .filter(|l| !l.is_empty())
        .map(Value::from)
        .collect()
}
#[derive(Debug)]
struct Item {
    title: String,
    value: String,
    full: Value,
}
fn items(v: &Value) -> Vec<Item> {
    rows(v)
        .into_iter()
        .map(|full| {
            if full.is_object() {
                let title = field(&full, &["title", "name", "text", "label"]);
                let value = prop(&full, &["data", "value"])
                    .map(text)
                    .unwrap_or_else(|| title.clone());
                Item { title, value, full }
            } else {
                let raw = text(&full);
                let (name, value) = raw.split_once('|').unwrap_or((&raw, &raw));
                let title = name
                    .strip_prefix('[')
                    .and_then(|s| s.split_once(']'))
                    .map_or(name, |(_, t)| t);
                Item {
                    title: title.into(),
                    value: value.into(),
                    full,
                }
            }
        })
        .collect()
}
fn popup(owner: HWND, choices: &[Item]) -> Result<Option<usize>> {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return Err(Error::step("无法创建菜单"));
        }
        for (i, c) in choices.iter().enumerate() {
            let style = if matches!(c.title.as_str(), "-" | "---") {
                MF_SEPARATOR
            } else {
                MF_STRING
            };
            if AppendMenuW(
                menu,
                style,
                i + 1,
                wide(&c.title.replace('&', "&&")).as_ptr(),
            ) == 0
            {
                DestroyMenu(menu);
                return Err(Error::step("添加菜单项失败"));
            }
        }
        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        let id = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTBUTTON,
            pt.x,
            pt.y,
            0,
            owner,
            null(),
        );
        DestroyMenu(menu);
        Ok((id as usize).checked_sub(1).filter(|&i| i < choices.len()))
    }
}
fn show_menu(p: &Values) -> Result<Value> {
    let choices = items(p.get("menudata").unwrap_or(&Value::Null));
    if choices.is_empty() {
        return Err(Error::step("菜单没有选项"));
    }
    let run = move || unsafe {
        let owner = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            wide("STATIC").as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if owner.is_null() {
            return Err(Error::step("无法创建菜单所属窗口"));
        }
        SetForegroundWindow(owner);
        let result = popup(owner, &choices);
        DestroyWindow(owner);
        let Some(i) = result? else {
            return Ok(Value::Null);
        };
        let c = &choices[i];
        let item = if c.full.is_object() {
            c.full.clone()
        } else {
            json!({"title":c.title,"data":c.value})
        };
        Ok(json!({"selectedItemData":c.value,"selectedItem":item,"clickButton":"Left"}))
    };
    if flag(p, "waitmenuclose", true) {
        run()
    } else {
        thread::Builder::new()
            .name("quicker-menu".into())
            .spawn(run)
            .map_err(|e| Error::step(e.to_string()))?;
        Ok(json!({}))
    }
}
fn add_item(h: HWND, id: i32, title: &str) -> Result<()> {
    if send(h, id, LB_ADDSTRING, 0, wide(title).as_ptr() as _) < 0 {
        return Err(Error::step("添加列表项失败"));
    }
    Ok(())
}
fn selection_output(
    options: &[Item],
    selected: &BTreeSet<usize>,
    filter: &str,
    operation: &str,
) -> Value {
    let first = selected.first().map(|&i| &options[i]);
    let full: Vec<_> = selected.iter().map(|&i| &options[i].full).collect();
    let values: Vec<_> = selected.iter().map(|&i| &options[i].value).collect();
    json!({"textValue":first.map_or("",|i|i.value.as_str()),"selectedIndex":selected.first().map_or(-1,|&i|i as i64),
        "selectedIndexList":selected,"multiSelected":values,"extraOperation":operation,"selectedFullItems":full,
        "selectedItemTitle":first.map_or("",|i|i.title.as_str()),"filterContent":filter})
}
fn select(p: &Values) -> Result<Value> {
    let options = items(p.get("items").unwrap_or(&Value::Null));
    let operations = items(p.get("operations").unwrap_or(&Value::Null));
    let allow_empty = flag(p, "allowokwhenempty", false);
    if options.is_empty() && !allow_empty {
        return Err(Error::step("没有可选项"));
    }
    let multi = match s(p, "type", "single").as_str() {
        "single" => false,
        "multi" => true,
        _ => return Err(Error::step("选择类型无效")),
    };
    let list = if multi { MULTI } else { LIST };
    let defaults = s(
        p,
        if multi {
            "defaultvaluemulti"
        } else {
            "defaultvalue"
        },
        "",
    );
    let defaults: BTreeSet<_> = defaults.lines().collect();
    let mut selected: BTreeSet<_> = options
        .iter()
        .enumerate()
        .filter(|(_, v)| defaults.contains(v.value.as_str()))
        .map(|(i, _)| i)
        .take(if multi { usize::MAX } else { 1 })
        .collect();
    let mut shown = Vec::new();
    let filter = s(p, "filtercontent", "");
    let show_filter = match s(p, "showfilter", "auto").as_str() {
        "0" => false,
        "1" => true,
        _ => options.len() > 10 || !filter.is_empty(),
    };
    dialog(602, null_mut(), p, |h, event| {
        match event {
            Event::Init => {
                set(h, 0, &s(p, "prompt", "请选择"));
                set(
                    h,
                    NOTE,
                    &s(
                        p,
                        "note",
                        if multi {
                            "单击选项可选中或取消选择"
                        } else {
                            "请选择一项"
                        },
                    ),
                );
                if show_filter {
                    set(h, EDIT, &filter)
                }
                visible(h, EDIT, show_filter);
                visible(h, LIST, !multi);
                visible(h, MULTI, multi);
                visible(h, MORE, !operations.is_empty());
                let seconds = s(p, "autocloseseconds", "0").parse::<f64>().unwrap_or(0.);
                if seconds > 0. {
                    unsafe {
                        SetTimer(h, 1, (seconds * 1000.) as u32, None);
                    }
                }
            }
            Event::Timer => return Ok(Some(Value::Null)),
            Event::Command(id, LBN_SELCHANGE) if id == list => {
                if !multi {
                    selected.clear()
                }
                for (row, &i) in shown.iter().enumerate() {
                    if send(h, list, LB_GETSEL, row, 0) > 0 {
                        selected.insert(i);
                    } else {
                        selected.remove(&i);
                    }
                }
                if multi || !flag(p, "enablequickconfirm", true) || selected.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(selection_output(
                    &options,
                    &selected,
                    &read(h, EDIT),
                    "",
                )));
            }
            Event::Command(IDOK | MORE, _) | Event::Command(LIST, LBN_DBLCLK) => {
                if !allow_empty && selected.is_empty() {
                    warn(h, "请先选择一项");
                    return Ok(None);
                }
                let op = if matches!(event, Event::Command(MORE, _)) {
                    let Some(i) = popup(h, &operations)? else {
                        return Ok(None);
                    };
                    &operations[i].value
                } else {
                    ""
                };
                return Ok(Some(selection_output(
                    &options,
                    &selected,
                    &read(h, EDIT),
                    op,
                )));
            }
            Event::Command(EDIT, EN_CHANGE) => {}
            _ => return Ok(None),
        }
        let needle = read(h, EDIT).to_lowercase();
        shown.clear();
        send(h, list, LB_RESETCONTENT, 0, 0);
        for (i, item) in options.iter().enumerate() {
            if !needle.is_empty()
                && !item.title.to_lowercase().contains(&needle)
                && !item.value.to_lowercase().contains(&needle)
            {
                continue;
            }
            add_item(h, list, &item.title)?;
            if selected.contains(&i) {
                if multi {
                    send(h, list, LB_SETSEL, 1, shown.len() as _);
                } else {
                    send(h, list, LB_SETCURSEL, shown.len(), 0);
                }
            }
            shown.push(i);
        }
        Ok(None)
    })
}
fn manage(p: &Values) -> Result<Value> {
    if ["addsubprogram", "editsubprogram", "titledelegate"]
        .iter()
        .any(|k| !s(p, k, "").is_empty())
    {
        return Err(Error::step("暂不支持列表子程序或自定义显示表达式"));
    }
    let mut data = rows(p.get("list").unwrap_or(&Value::Null));
    let sep = s(p, "seperator", "|");
    let allowed = [
        flag(p, "allowadd", true),
        flag(p, "allowedit", true),
        flag(p, "allowdelete", true),
    ];
    dialog(604, null_mut(), p, |h, event| {
        let index = send(h, LIST, LB_GETCURSEL, 0, 0) as usize;
        let next = match event {
            Event::Init => {
                set(h, 0, &s(p, "wintitle", "管理列表"));
                set(h, NOTE, &s(p, "note", "双击编辑列表项，点击确定保存。"));
                for (i, ok) in allowed.iter().enumerate() {
                    unsafe {
                        EnableWindow(GetDlgItem(h, 615 + i as i32), *ok as _);
                    }
                }
                0
            }
            Event::Command(IDOK, _) => return Ok(Some(json!({"list":data}))),
            Event::Command(615 | 616, _) | Event::Command(LIST, LBN_DBLCLK) => {
                let new = matches!(event, Event::Command(615, _));
                if (new && !allowed[0]) || (!new && (!allowed[1] || index >= data.len())) {
                    return Ok(None);
                }
                let old = if new {
                    ""
                } else {
                    data[index]
                        .as_str()
                        .ok_or_else(|| Error::step("仅支持编辑文本项"))?
                };
                let args = json!({"prompt":if new{"添加项"}else{"编辑项"},"defaultvalue":old});
                let result = input(args.as_object().unwrap(), h)?;
                if result.is_null() {
                    return Ok(None);
                }
                if new {
                    data.push(result["textValue"].clone());
                    data.len() - 1
                } else {
                    data[index] = result["textValue"].clone();
                    index
                }
            }
            Event::Command(617, _) if allowed[2] && index < data.len() => {
                data.remove(index);
                index.min(data.len().saturating_sub(1))
            }
            Event::Command(618, _) if index > 0 && index < data.len() => {
                data.swap(index, index - 1);
                index - 1
            }
            Event::Command(619, _) if index < data.len().saturating_sub(1) => {
                data.swap(index, index + 1);
                index + 1
            }
            _ => return Ok(None),
        };
        send(h, LIST, LB_RESETCONTENT, 0, 0);
        for item in &data {
            let raw = text(item);
            let title = if flag(p, "parsedata", false) {
                raw.split_once(&sep).map_or(raw.as_str(), |(t, _)| t)
            } else {
                &raw
            };
            add_item(h, LIST, title)?;
        }
        send(h, LIST, LB_SETCURSEL, next, 0);
        Ok(None)
    })
}

// 文本窗口在自己的消息线程运行。跨线程命令只经过 Rust 通道，拒绝外部窗口句柄。
type Response = mpsc::Sender<Value>;
struct Request {
    op: String,
    text: String,
    reply: Response,
}
struct TextWindow {
    action: String,
    key: String,
    handle: isize,
    tx: mpsc::Sender<Request>,
}
static WINDOWS: Mutex<Vec<TextWindow>> = Mutex::new(Vec::new());
fn snapshot(h: HWND, operation: &str, exists: bool) -> Value {
    let mut rc = RECT::default();
    unsafe {
        GetWindowRect(h, &mut rc);
    }
    let (mut first, mut last) = (0u32, 0u32);
    send(
        h,
        EDIT,
        EM_GETSEL,
        &mut first as *mut _ as _,
        &mut last as *mut _ as _,
    );
    let result = read(h, EDIT);
    let selected: Vec<_> = result
        .encode_utf16()
        .skip(first as usize)
        .take(last.saturating_sub(first) as usize)
        .collect();
    json!({"resultText":result,"selectedOperation":operation,"windowHandle":h as isize,
        "selectedText":String::from_utf16_lossy(&selected),"caretPosition":first,
        "windowPosition":format!("{},{},{},{}",rc.left,rc.top,rc.right,rc.bottom),"isWindowExists":exists})
}
fn fit_text(h: HWND) {
    unsafe {
        let mut area = RECT::default();
        let mut button = RECT::default();
        if GetClientRect(h, &mut area) == 0 || GetWindowRect(GetDlgItem(h, IDOK), &mut button) == 0
        {
            return;
        }
        let w = button.right - button.left;
        let height = button.bottom - button.top;
        let margin = height / 2;
        let y = (area.bottom - height - margin).max(margin);
        MoveWindow(
            GetDlgItem(h, EDIT),
            margin,
            margin,
            (area.right - margin * 2).max(1),
            (y - 3 * margin).max(1),
            1,
        );
        MoveWindow(GetDlgItem(h, MORE), margin, y, w * 3 / 2, height, 1);
        MoveWindow(
            GetDlgItem(h, IDOK),
            area.right - w - margin,
            y,
            w,
            height,
            1,
        );
    }
}
fn text_dialog(p: &Values, action: String, key: String, ready: mpsc::Sender<Result<Value>>) {
    let (tx, rx) = mpsc::channel::<Request>();
    let mut waiters = Vec::<Response>::new();
    let mut handle = 0;
    let operations = items(p.get("operations").unwrap_or(&Value::Null));
    let result = dialog(603, null_mut(), p, |h, event| {
        match event {
            Event::Init => {
                set(h, 0, &s(p, "title", "文本窗口"));
                set(h, EDIT, &s(p, "text", ""));
                let caret = s(p, "caretposition", "0").parse::<i32>().unwrap_or(0);
                let pos = if caret < 0 {
                    unsafe { GetWindowTextLengthW(GetDlgItem(h, EDIT)) }
                } else {
                    caret
                };
                send(h, EDIT, EM_SETSEL, pos as _, pos as _);
                send(h, EDIT, EM_SCROLLCARET, 0, 0);
                visible(h, MORE, !operations.is_empty());
                fit_text(h);
                if unsafe { SetTimer(h, 1, 80, None) } == 0 {
                    return Err(Error::step("创建文本窗口定时器失败"));
                }
                handle = h as isize;
                WINDOWS.lock().unwrap().push(TextWindow {
                    action: action.clone(),
                    key: key.clone(),
                    handle,
                    tx: tx.clone(),
                });
                let _ = ready.send(Ok(snapshot(h, "", true)));
            }
            Event::Timer => {
                while let Ok(request) = rx.try_recv() {
                    match request.op.as_str() {
                        "CLOSE_WINDOW" => {
                            waiters.push(request.reply);
                            return Ok(Some(snapshot(h, "", false)));
                        }
                        "WAIT_CLOSE" => {
                            waiters.push(request.reply);
                            continue;
                        }
                        "ACTIVATE_WINDOW" => unsafe {
                            ShowWindow(h, SW_RESTORE);
                            SetForegroundWindow(h);
                        },
                        "UPDATE" => set(h, EDIT, &request.text),
                        "APPEND_TEXT" => {
                            let v = wide(&request.text.replace("\r\n", "\n").replace('\n', "\r\n"));

                            let end = unsafe { GetWindowTextLengthW(GetDlgItem(h, EDIT)) };
                            send(h, EDIT, EM_SETSEL, end as _, end as _);
                            send(h, EDIT, EM_REPLACESEL, 1, v.as_ptr() as _);
                            send(h, EDIT, EM_SCROLLCARET, 0, 0);
                        }
                        _ => {}
                    }
                    let _ = request.reply.send(snapshot(h, "", true));
                }
            }
            Event::Command(MORE, _) => {
                if let Some(i) = popup(h, &operations)? {
                    return Ok(Some(snapshot(h, &operations[i].value, false)));
                }
            }
            Event::Close | Event::Command(IDOK, _) => return Ok(Some(snapshot(h, "", false))),
            Event::Resize => fit_text(h),
            _ => {}
        }
        Ok(None)
    });
    WINDOWS
        .lock()
        .unwrap()
        .retain(|entry| entry.handle != handle);
    match result {
        Err(e) => {
            let _ = ready.send(Err(e));
        }
        Ok(value) => {
            for sender in waiters {
                let _ = sender.send(value.clone());
            }
            let _ = ready.send(Ok(value));
        }
    }
}
fn request(tx: &mpsc::Sender<Request>, op: &str, value: String) -> Result<Value> {
    let (reply, rx) = mpsc::channel();
    tx.send(Request {
        op: op.into(),
        text: value,
        reply,
    })
    .map_err(|_| Error::step("文本窗口已关闭"))?;
    if op == "WAIT_CLOSE" {
        rx.recv().map_err(|_| Error::step("文本窗口已退出"))
    } else {
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| Error::step("文本窗口未响应"))
    }
}
fn show_text(p: &Values) -> Result<Value> {
    let action = s(p, "_actionid", "");
    let mut key = s(p, "autoclosekey", "=");
    if key == "=" {
        key = action.clone()
    }
    let op = s(p, "type", "NO_WAIT");
    let create = matches!(op.as_str(), "WAIT" | "NO_WAIT");
    let existing = {
        let windows = WINDOWS.lock().unwrap();
        // 宿主没有提供动作作者认证，因此枚举范围同样限制在当前动作内。
        let mut owned = windows.iter().rev().filter(|e| e.action == action);
        if matches!(op.as_str(), "GET_ALL_WINDOWS" | "GET_ACTION_WINDOWS") {
            let all = owned
                .map(|e| (e.handle.to_string(), Value::String(e.key.clone())))
                .collect::<Values>();
            return Ok(json!({"allWindows":all}));
        }
        owned
            .find(|e| e.key == key && (!key.is_empty() || !create))
            .map(|e| e.tx.clone())
    };
    if !create {
        if !matches!(
            op.as_str(),
            "CLOSE_WINDOW" | "WAIT_CLOSE" | "APPEND_TEXT" | "GET_WIN_INFO" | "ACTIVATE_WINDOW"
        ) {
            return Err(Error::step("未知文本窗口操作"));
        }
        if let Some(tx) = existing {
            return request(&tx, &op, s(p, "text", ""));
        }
        if op == "GET_WIN_INFO" {
            return Ok(json!({"isWindowExists":false,"windowHandle":0}));
        }
        return Err(Error::step("未找到该动作创建的文本窗口"));
    }
    if let Some(tx) = existing {
        if flag(p, "updateifexists", false) {
            let result = request(&tx, "UPDATE", s(p, "text", ""))?;
            return if op == "WAIT" {
                request(&tx, "WAIT_CLOSE", String::new())
            } else {
                Ok(result)
            };
        }
        request(&tx, "CLOSE_WINDOW", String::new())?;
    }
    let (ready, rx) = mpsc::channel();
    let params = p.clone();
    let worker = thread::Builder::new()
        .name("quicker-text".into())
        .spawn(move || text_dialog(&params, action, key, ready))
        .map_err(|e| Error::step(e.to_string()))?;
    let initial = rx.recv().map_err(|_| Error::step("创建文本窗口失败"))??;
    if op == "NO_WAIT" {
        return Ok(initial);
    }
    worker.join().map_err(|_| Error::step("文本窗口异常退出"))?;
    // WAIT 也需要收到关闭时的快照。
    rx.recv().map_err(|_| Error::step("文本窗口没有返回结果"))?
}

struct Field {
    key: String,
    title: String,
    kind: String,
    required: bool,
    original: Option<Value>,
    value: String,
}
fn form_fields(p: &Values) -> Result<Vec<Field>> {
    let def = match s(p, "operation", "variables").as_str() {
        "variables" => "formdef",
        "dict" => "formfordictdef",
        "dict_dynamic" => "dynamicformfordictdef",
        _ => return Err(Error::step("表单工作模式无效")),
    };
    let parse = |v: &Value| match v {
        Value::String(t) => {
            serde_json::from_str::<Value>(t).map_err(|_| Error::step("表单或词典的 JSON 格式无效"))
        }
        _ => Ok(v.clone()),
    };
    let definition = parse(p.get(def).ok_or_else(|| Error::step("缺少表单定义"))?)?;
    let dict = parse(p.get("dictvar").unwrap_or(&Value::Null))?;
    let fields = prop(&definition, &["fields", "items", "formItems", "controls"])
        .unwrap_or(&definition)
        .as_array()
        .ok_or_else(|| Error::step("表单需要 fields 字段数组"))?;
    if fields.is_empty() {
        return Err(Error::step("表单未定义字段"));
    }
    let mut seen = BTreeSet::new();
    fields
        .iter()
        .map(|item| {
            let key = if let Some(name) = item.as_str() {
                name.to_owned()
            } else {
                field(
                    item,
                    &[
                        "variableName",
                        "varName",
                        "variable",
                        "key",
                        "name",
                        "fieldName",
                        "field",
                        "dictKey",
                    ],
                )
            };
            if key.is_empty() || !seen.insert(key.clone()) {
                return Err(Error::step("表单字段名为空或重复"));
            }
            let title = field(item, &["title", "label", "caption", "displayName"]);
            let required = matches!(
                field(item, &["required", "isRequired"])
                    .to_lowercase()
                    .as_str(),
                "true" | "1"
            );
            let original = dict.get(&key).cloned();
            let value = original
                .as_ref()
                .or_else(|| prop(item, &["defaultValue", "value"]))
                .map(text)
                .unwrap_or_default();
            let mut kind = field(item, &["type", "valueType", "controlType", "inputType"])
                .to_ascii_lowercase();
            if original
                .as_ref()
                .is_some_and(|v| v.is_object() || v.is_array())
                || matches!(kind.as_str(), "password" | "secret" | "hidden")
            {
                return Err(Error::step(format!("不支持该表单字段类型：{key}")));
            }
            if original.as_ref().is_some_and(Value::is_number) {
                kind = "number".into()
            }
            if original.as_ref().is_some_and(Value::is_boolean) {
                kind = "boolean".into()
            }
            Ok(Field {
                title: if title.is_empty() { key.clone() } else { title },
                kind,
                key,
                required,
                original,
                value,
            })
        })
        .collect()
}
fn changes(fields: &[Field]) -> Result<Values> {
    let mut updates = Values::new();
    for f in fields {
        let v = f.value.trim();
        let invalid = || Error::step(format!("请检查「{}」的填写内容", f.title));
        if f.required && v.is_empty() {
            return Err(invalid());
        }
        if f.original.as_ref().is_some_and(|old| text(old) == f.value) {
            continue;
        }
        let value = match f.kind.as_str() {
            "number" | "numeric" => number(v).map_err(|_| invalid())?,
            "integer" => Value::from(v.parse::<i64>().map_err(|_| invalid())?),
            "bool" | "boolean" | "checkbox" => match v.to_lowercase().as_str() {
                "true" | "1" | "是" => true.into(),
                "false" | "0" | "否" => false.into(),
                _ => return Err(invalid()),
            },
            "date" | "datetime" | "date_time" if !v.is_empty() && !check_date(v) => {
                return Err(invalid());
            }
            _ => Value::from(f.value.as_str()),
        };
        updates.insert(f.key.clone(), value);
    }
    Ok(updates)
}
fn form(p: &Values) -> Result<Value> {
    let mut fields = form_fields(p)?;
    let buttons = items(p.get("custombuttons").unwrap_or(&Value::Null));
    const PAGE: usize = 6;
    let pages = fields.len().div_ceil(PAGE);
    let mut page = 0;
    dialog(605, null_mut(), p, |h, event| {
        match event {
            Event::Init => {
                set(h, NOTE, &s(p, "help", ""));
                let confirm = s(p, "confirm", "");
                if !confirm.is_empty() {
                    set(h, IDOK, &confirm.replace('_', "&"))
                }
                visible(h, MORE, !buttons.is_empty());
                for id in [620, 621] {
                    visible(h, id, pages > 1)
                }
            }
            Event::Command(id @ (620 | 621 | IDOK | MORE), _) => {
                for (i, f) in fields.iter_mut().skip(page * PAGE).take(PAGE).enumerate() {
                    f.value = read(h, 640 + i as i32)
                }
                match id {
                    620 => page = page.saturating_sub(1),
                    621 => page = (page + 1).min(pages - 1),
                    _ => {
                        let button = if id == MORE {
                            let Some(i) = popup(h, &buttons)? else {
                                return Ok(None);
                            };
                            buttons[i].value.as_str()
                        } else {
                            ""
                        };
                        match changes(&fields) {
                            Ok(updated) => {
                                return Ok(Some(
                                    json!({"dictVar":updated,"button":button,"selectedGroup":s(p,"selectedgroup","")}),
                                ));
                            }
                            Err(e) => {
                                warn(h, &e.message);
                                return Ok(None);
                            }
                        }
                    }
                }
            }
            _ => return Ok(None),
        }
        let mut title = s(p, "title", "填写表单");
        if pages > 1 {
            title.push_str(&format!("  ({}/{pages})", page + 1))
        }
        set(h, 0, &title);
        unsafe {
            EnableWindow(GetDlgItem(h, 620), (page != 0) as _);
            EnableWindow(GetDlgItem(h, 621), (page + 1 < pages) as _);
        }
        for i in 0..PAGE {
            let field = fields.get(page * PAGE + i);
            let label = 630 + i as i32;
            let edit = 640 + i as i32;
            visible(h, label, field.is_some());
            visible(h, edit, field.is_some());
            if let Some(f) = field {
                set(
                    h,
                    label,
                    &format!("{}{}", if f.required { "* " } else { "" }, f.title),
                );
                set(h, edit, &f.value);
            }
        }
        Ok(None)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(v: Value) -> Values {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn cancellation_never_writes_changes() {
        for op in [
            "form",
            "userinput",
            "select",
            "selectfile",
            "selectfolder",
            "showmenu",
        ] {
            assert!(finish(op, &Values::new(), Value::Null).is_err());
            let p = args(json!({"stopifcancel":"False","stopiffail":false}));
            assert_eq!(
                finish(op, &p, Value::Null).unwrap(),
                args(json!({"isSuccess":false}))
            );
        }
        assert_eq!(
            finish("managelist", &Values::new(), Value::Null).unwrap(),
            args(json!({"isSuccess":false}))
        );
        assert!(finish("select", &args(json!({"stopiffail":false})), Value::Null).is_err());
    }

    #[test]
    fn input_validation() {
        let r = Regex::new("^a+$").unwrap();
        assert!(input_value("text", "aba", false, Some(&r)).is_err());
        assert!(input_value("text", " ", true, None).is_err());
        assert_eq!(
            input_value("text", "", false, None).unwrap()["isEmpty"],
            true
        );
        assert_eq!(
            input_value("number", "-23.5", true, None).unwrap()["numberValue"],
            -23.5
        );
        assert!(input_value("number", "NaN", true, None).is_err());
        assert!(input_value("date_time", "2026-02-29", true, None).is_err());
        assert!(input_value("date_time", "2024-02-29 18:30", true, None).is_ok());
    }

    #[test]
    fn native_file_formats() {
        assert_eq!(
            file_filter("文本|*.txt|所有|*.*").unwrap(),
            wide("文本\0*.txt\0所有\0*.*\0")
        );
        assert!(file_filter("图片|*.png|多余").is_err());
        let paths = file_paths(&wide("C:\\动作\0甲.txt\0乙.txt\0"), true).unwrap();
        assert_eq!(
            paths["pathList"],
            json!(["C:\\动作\\甲.txt", "C:\\动作\\乙.txt"])
        );
        assert_eq!(paths["path"], "C:\\动作\\甲.txt");
        assert_eq!(
            file_paths(&wide("D:\\test.xls\0"), true).unwrap()["pathList"],
            json!(["D:\\test.xls"])
        );
    }

    #[test]
    fn original_indices_and_menu_data() {
        let entries = items(&json!("一|1\n二|2\n三|3|x\n四"));
        let output = selection_output(&entries, &BTreeSet::from([1, 2]), "二", "打开");
        assert_eq!(output["textValue"], "2");
        assert_eq!(output["selectedIndex"], 1);
        assert_eq!(output["selectedIndexList"], json!([1, 2]));
        assert_eq!(output["multiSelected"], json!(["2", "3|x"]));
        assert_eq!(output["selectedFullItems"], json!(["二|2", "三|3|x"]));
        assert_eq!(output["extraOperation"], "打开");
        let menu = items(&json!([{"Title":"标题","Data":"a"}]));
        assert_eq!(menu[0].value, "a");
    }

    #[test]
    fn form_patch_only_contains_changed_fields() {
        let p = args(
            json!({"operation":"dict_dynamic","dictvar":{"name":"甲","flag":false,"other":"未列出"},
            "dynamicformfordictdef":r#"{"Fields":[{"Key":"name","IsRequired":true},{"Key":"flag"},{"Key":"n","Type":"number","DefaultValue":"3.5"}]}"#}),
        );
        let mut fields = form_fields(&p).unwrap();
        fields[1].value = "是".into();
        assert_eq!(
            changes(&fields).unwrap(),
            args(json!({"flag":true,"n":3.5}))
        );
        fields[0].value.clear();
        assert!(changes(&fields).is_err());
        assert!(
            form_fields(&args(
                json!({"formdef":{"Fields":[{"Key":"secret","Type":"Password"}]}})
            ))
            .is_err()
        );
    }

    #[test]
    fn querying_absent_text_window_does_not_open_one() {
        let p = args(json!({"type":"GET_WIN_INFO","_actionid":"test-action"}));
        assert_eq!(show_text(&p).unwrap()["isWindowExists"], false);
    }

    #[test]
    fn hidden_dialog_resources_and_text_selection() {
        // 模板不含 WS_VISIBLE，不调 ShowWindow，仅访问当前线程创建的控件。
        unsafe {
            for id in 600usize..=605 {
                // embed-resource 只给 bin 链接资源。测试从 RC 生成的 .res 记录取出模板，保持 DWORD 对齐。
                let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/app.lib"));
                let mut offset = 0;
                let dword =
                    |n: usize| u32::from_le_bytes(bytes[n..n + 4].try_into().unwrap()) as usize;
                let template = loop {
                    let len = dword(offset);
                    let header = dword(offset + 4);
                    assert!(header >= 16);
                    if dword(offset + 8) == 0x0005ffff && dword(offset + 12) == (id << 16) | 0xffff
                    {
                        break &bytes[offset + header..offset + header + len];
                    }
                    offset += (len + header).next_multiple_of(4);
                };
                let mut aligned = vec![0u32; template.len().div_ceil(4)];
                std::ptr::copy_nonoverlapping(
                    template.as_ptr(),
                    aligned.as_mut_ptr().cast(),
                    template.len(),
                );
                let h = CreateDialogIndirectParamW(
                    GetModuleHandleW(null()),
                    aligned.as_ptr().cast(),
                    null_mut(),
                    None,
                    0,
                );
                assert!(
                    !h.is_null(),
                    "资源 {id} 加载失败 {:?}",
                    std::io::Error::last_os_error()
                );
                assert_eq!(IsWindowVisible(h), 0);
                assert!(!GetDlgItem(h, IDOK).is_null());
                match id {
                    600 | 601 => {
                        set(h, EDIT, "示例");
                        assert_eq!(read(h, EDIT), "示例");
                    }
                    602 | 604 => {
                        for list in [LIST, MULTI] {
                            if id == 604 && list == MULTI {
                                continue;
                            }
                            add_item(h, list, "甲").unwrap();
                            add_item(h, list, "乙").unwrap();
                            if list == MULTI {
                                send(h, list, LB_SETSEL, 1, 1);
                            } else {
                                send(h, list, LB_SETCURSEL, 1, 0);
                            }
                            assert_eq!(send(h, list, LB_GETSEL, 1, 0), 1);
                            assert_eq!(send(h, list, LB_GETSEL, 0, 0), 0);
                        }
                    }
                    603 => {
                        set(h, EDIT, "甲🧪乙\n两行");
                        send(h, EDIT, EM_SETSEL, 1, 3);
                        let v = snapshot(h, "保存", true);
                        assert_eq!(v["selectedText"], "🧪");
                        assert_eq!(v["resultText"], "甲🧪乙\r\n两行");
                    }
                    605 => {
                        set(h, 645, "第六项");
                        assert_eq!(read(h, 645), "第六项");
                    }
                    _ => unreachable!(),
                }
                DestroyWindow(h);
            }
        }
    }
}

/// 文本工具共享已有的文件和屏幕选择器，把选择结果适配为旧动作使用的文本。
fn text_selection(p: &Values) -> Result<Value> {
    let op = s(p, "operation", "");
    let prior = s(p, "currvalue", "");
    let result = match op.as_str() {
        "SelectSingleFile" | "SelectMultiFile" | "SelectSavePath" | "SelectSingleFolder" => {
            let params = file_tool_options(&op, &prior);
            let v = if op == "SelectSingleFolder" {
                select_folder(&params)?
            } else {
                select_file(&params)?
            };
            if v.is_null() {
                return Ok(Value::Null);
            }
            file_tool_output(&op, &v)?
        }
        "SelectLocationPoint"
        | "SelectLocationArea"
        | "SelectWindowHandle"
        | "SelectProcessPath"
        | "SelectProcessName" => {
            let r = crate::pictures::pick(op != "SelectLocationArea")?;
            let window = if matches!(op.as_str(), "SelectLocationPoint" | "SelectLocationArea") {
                None
            } else {
                Some(Target::at_point(POINT {
                    x: r.left,
                    y: r.top,
                }))
            };
            screen_tool_output(&op, r, window.as_ref())?
        }
        _ => return Err(Error::step(format!("不支持的文本选择工具 {op}"))),
    };
    Ok(json!({"output":result}))
}
fn file_tool_options(op: &str, previous: &str) -> Values {
    let kind = match op {
        "SelectSavePath" => "saveFile",
        "SelectMultiFile" => "openMultiFile",
        _ => "openFile",
    };
    let mut p = Values::from_iter([
        ("type".into(), kind.into()),
        ("filter".into(), "所有文件|*.*".into()),
        ("defaultext".into(), "".into()),
    ]);
    let path = Path::new(previous.lines().last().unwrap_or_default().trim());
    // 只把本地磁盘路径作为提示，动作不能用初始文件名发起 UNC 访问。
    if matches!(path.components().next(),Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(),std::path::Prefix::Disk(_)))
        && path.is_absolute()
    {
        let dir = if op == "SelectSingleFolder" {
            Some(path)
        } else {
            path.parent()
        };
        if let Some(dir) = dir {
            p.insert("initdir".into(), dir.to_string_lossy().into_owned().into());
        }
        if op == "SelectSavePath"
            && let Some(name) = path.file_name()
        {
            p.insert(
                "initfilename".into(),
                name.to_string_lossy().into_owned().into(),
            );
        }
    }
    p
}
fn file_tool_output(op: &str, v: &Value) -> Result<String> {
    let result = text(
        &v[if op == "SelectMultiFile" {
            "pathList"
        } else {
            "path"
        }],
    );
    if result.is_empty() {
        return Err(Error::step("没有选中文件或目录"));
    }
    Ok(result)
}
fn screen_tool_output(op: &str, r: RECT, window: Option<&Target>) -> Result<String> {
    let value = match op {
        "SelectLocationPoint" => format!("{},{}", r.left, r.top),
        "SelectLocationArea" => format!("{},{},{},{}", r.left, r.top, r.right, r.bottom),
        "SelectWindowHandle" => window
            .filter(|t| t.hwnd != 0)
            .map(|t| t.hwnd.to_string())
            .unwrap_or_default(),
        "SelectProcessName" => window.map(|t| t.app.clone()).unwrap_or_default(),
        "SelectProcessPath" => window.map(|t| t.path.clone()).unwrap_or_default(),
        _ => return Err(Error::step("未知目标类型")),
    };
    if value.is_empty() {
        return Err(Error::step("无法取得选中窗口的信息"));
    }
    Ok(value)
}
#[cfg(test)]
mod text_tool_tests {
    use super::*;
    #[test]
    fn text_select_tools_format_files_area_and_target_without_interacting() {
        let files = json!({"path":"甲","pathList":["甲","乙"]});
        assert_eq!(
            file_tool_output("SelectMultiFile", &files).unwrap(),
            "甲\r\n乙"
        );
        assert_eq!(file_tool_output("SelectSingleFile", &files).unwrap(), "甲");
        assert_eq!(
            file_tool_options("SelectSavePath", r"D:\docs\甲.txt")["initfilename"],
            "甲.txt"
        );
        assert!(!file_tool_options("SelectSingleFile", r"\\server\file").contains_key("initdir"));
        let r = RECT {
            left: -28,
            top: 11,
            right: 54,
            bottom: 51,
        };
        assert_eq!(
            screen_tool_output("SelectLocationArea", r, None).unwrap(),
            "-28,11,54,51"
        );
        assert_eq!(
            screen_tool_output("SelectLocationPoint", r, None).unwrap(),
            "-28,11"
        );
        assert!(screen_tool_output("SelectWindowHandle", r, None).is_err());
        let t = Target {
            hwnd: 15,
            app: "sample.exe".into(),
            ..Default::default()
        };
        assert_eq!(
            screen_tool_output("SelectProcessName", r, Some(&t)).unwrap(),
            "sample.exe"
        );
        assert_eq!(
            screen_tool_output("SelectWindowHandle", r, Some(&t)).unwrap(),
            "15"
        );
    }
}
