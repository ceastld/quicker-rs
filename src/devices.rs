//! 以动作触发时的窗口为目标。用户未松开的按键不强制释放，动作模拟的按下在退出时配对清理。
mod inputscript;
use crate::{desktop::Target, keys};
pub(crate) use inputscript::needs_input_root;
use quicker_engine::{Error, Options, Result, Value, Values};
use serde_json::json;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::POINT,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

fn invalid(msg: &str) -> Error {
    Error::step(msg)
}
fn string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        _ => v.to_string(),
    }
}
fn get<'a>(p: &'a Values, k: &str) -> Option<&'a Value> {
    p.iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(k))
        .map(|(_, v)| v)
}
fn text(p: &Values, k: &str, d: &str) -> String {
    get(p, k).map(string).unwrap_or_else(|| d.to_owned())
}
fn number(p: &Values, k: &str, d: i32) -> Result<i32> {
    match get(p, k) {
        None => Ok(d),
        Some(v) => string(v)
            .trim()
            .parse()
            .map_err(|_| Error::step(format!("参数 {k} 应为整数"))),
    }
}
fn flag(p: &Values, k: &str) -> bool {
    matches!(text(p, k, "").to_ascii_lowercase().as_str(), "true" | "1")
}
fn as_map(v: Value) -> Result<Values> {
    let Value::Object(m) = v else { unreachable!() };
    Ok(m)
}
fn key(raw: &str) -> Result<u16> {
    let normalized = raw.trim().to_ascii_lowercase();
    let k = normalized.strip_prefix("vk_").unwrap_or(&normalized);
    Ok(match k {
        "ctrl" | "control" => VK_CONTROL,
        "alt" | "menu" => VK_MENU,
        "shift" => VK_SHIFT,
        "win" | "lwin" => VK_LWIN,
        "rwin" => VK_RWIN,
        "lcontrol" | "lctrl" => VK_LCONTROL,
        "rcontrol" | "rctrl" => VK_RCONTROL,
        "lshift" => VK_LSHIFT,
        "rshift" => VK_RSHIFT,
        "lbutton" => VK_LBUTTON,
        "rbutton" => VK_RBUTTON,
        "mbutton" => VK_MBUTTON,
        "xbutton1" => VK_XBUTTON1,
        "xbutton2" => VK_XBUTTON2,
        "capital" | "capslock" => VK_CAPITAL,
        "return" => VK_RETURN,
        "back" => VK_BACK,
        "prior" => VK_PRIOR,
        "next" => VK_NEXT,
        "numlock" => VK_NUMLOCK,
        "scrolllock" => VK_SCROLL,
        "printscreen" => VK_SNAPSHOT,
        _ if k.len() > 1 && k.bytes().all(|b| b.is_ascii_digit()) => k
            .parse::<u16>()
            .ok()
            .filter(|v| (1..=254).contains(v))
            .ok_or_else(|| invalid("无效的虚拟键码"))?,
        _ => {
            let chord = keys::parse(k).map_err(Error::step)?;
            if chord.modifiers != 0 {
                return Err(invalid("此处需要一个按键"));
            }
            chord.key
        }
    })
}
fn parse_keys(v: &Value) -> Result<(Vec<u16>, Vec<u16>)> {
    if let Some(s) = v.as_str() {
        if s.trim_start().starts_with('{') {
            return parse_keys(
                &serde_json::from_str::<Value>(s).map_err(|_| invalid("按键数据 JSON 错误"))?,
            );
        }
        let chord = keys::parse(s).map_err(Error::step)?;
        let mods = [
            (MOD_CONTROL, VK_CONTROL),
            (MOD_ALT, VK_MENU),
            (MOD_SHIFT, VK_SHIFT),
            (MOD_WIN, VK_LWIN),
        ]
        .into_iter()
        .filter_map(|(m, k)| (chord.modifiers & m != 0).then_some(k))
        .collect();
        return Ok((mods, vec![chord.key]));
    }
    let obj = v
        .as_object()
        .ok_or_else(|| invalid("按键步骤需要 CtrlKeys / Keys 或快捷键文本"))?;
    let read = |name: &str| -> Result<Vec<u16>> {
        let Some(entries) = get(obj, name) else {
            return Ok(vec![]);
        };
        let list = entries
            .as_array()
            .ok_or_else(|| invalid("按键必须为数组"))?;
        if list.len() > 64 {
            return Err(invalid("按键过多"));
        }
        list.iter()
            .map(|v| {
                if let Some(n) = v.as_u64() {
                    if (1..=254).contains(&n) {
                        Ok(n as u16)
                    } else {
                        Err(invalid("虚拟键码不在范围内"))
                    }
                } else {
                    key(&string(v))
                }
            })
            .collect()
    };
    let mods = read("ctrlkeys")?;
    let keys = read("keys")?;
    if keys.is_empty() {
        return Err(invalid("请指定主键"));
    }
    Ok((mods, keys))
}
fn event(k: u16, up: bool) -> INPUT {
    let extra = if matches!(
        k,
        VK_LWIN | VK_RWIN | VK_RMENU | VK_RCONTROL | VK_DELETE | VK_INSERT | VK_PRIOR..=VK_DOWN
    ) {
        KEYEVENTF_EXTENDEDKEY
    } else {
        0
    };
    keys::input(k, 0, extra | if up { KEYEVENTF_KEYUP } else { 0 })
}
fn button(name: &str, up: bool) -> Result<INPUT> {
    let (down, release, data) = match name {
        "left" => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
        "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
        "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
        "x1" => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 1),
        "x2" => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 2),
        _ => return Err(invalid("未知鼠标按键")),
    };
    Ok(mouse_event(if up { release } else { down }, data))
}
fn mouse_event(flags: u32, data: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                mouseData: data,
                ..Default::default()
            },
        },
    }
}
fn send(events: &[INPUT]) -> Result<()> {
    if unsafe {
        SendInput(
            events.len() as u32,
            events.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    } != events.len() as u32
    {
        return Err(invalid("系统拒绝模拟输入"));
    }
    Ok(())
}
fn point() -> Result<POINT> {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) } == 0 {
        return Err(invalid("无法取得鼠标位置"));
    }
    Ok(pt)
}
fn place(pt: POINT) -> Result<()> {
    if unsafe { SetCursorPos(pt.x, pt.y) } == 0 {
        return Err(invalid("移动鼠标失败"));
    }
    Ok(())
}
fn xy(raw: &str) -> Result<POINT> {
    let (x, y) = raw
        .split_once(',')
        .ok_or_else(|| invalid("坐标格式应为 x,y"))?;
    Ok(POINT {
        x: x.trim().parse().map_err(|_| invalid("X 坐标无效"))?,
        y: y.trim().parse().map_err(|_| invalid("Y 坐标无效"))?,
    })
}

pub(crate) struct Devices {
    start: Instant,
    timeout: Duration,
    cancel: Arc<AtomicBool>,
    origin: Option<POINT>,
    input_root: Option<std::path::PathBuf>,
    held: Vec<(String, INPUT)>,
}
impl Drop for Devices {
    fn drop(&mut self) {
        for (_, release) in self.held.drain(..).rev() {
            let _ = send(&[release]);
        }
    }
}
impl Devices {
    pub(crate) fn new(o: &Options) -> Self {
        Self {
            start: Instant::now(),
            timeout: o.timeout,
            cancel: o.cancel.clone(),
            origin: point().ok(),
            input_root: None,
            held: Vec::new(),
        }
    }
    fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Error::new("CANCELLED", "动作已取消"));
        }
        if self.start.elapsed() >= self.timeout {
            return Err(Error::new("TIMEOUT", "等待输入超时"));
        }
        Ok(())
    }
    fn wait(&self, ms: i32) -> Result<()> {
        let duration = Duration::from_millis(ms.max(0) as u64);
        let begin = Instant::now();
        while begin.elapsed() < duration {
            self.check()?;
            thread::sleep(
                duration
                    .saturating_sub(begin.elapsed())
                    .min(Duration::from_millis(10)),
            );
        }
        self.check()
    }
    fn press(&mut self, id: String, down: INPUT, up: INPUT) -> Result<()> {
        if self.held.iter().any(|(name, _)| *name == id) {
            return Err(invalid("按键已按下"));
        }
        send(&[down])?;
        self.held.push((id, up));
        Ok(())
    }
    fn release(&mut self, id: &str) -> Result<()> {
        let index = self
            .held
            .iter()
            .position(|(k, _)| k == id)
            .ok_or_else(|| invalid("只允许松开本次动作按下的键"))?;
        send(&[self.held[index].1])?;
        self.held.remove(index);
        Ok(())
    }
    fn down(&mut self, k: u16) -> Result<()> {
        if k <= VK_XBUTTON2 || unsafe { GetAsyncKeyState(k as i32) } < 0 {
            return Err(invalid("按键已由用户按住，或不属于键盘"));
        }
        self.press(k.to_string(), event(k, false), event(k, true))
    }
    fn ready(&self, target: &Target) -> Result<()> {
        if self.held.is_empty() {
            for _ in 0..75 {
                if !keys::modifiers_down() {
                    break;
                }
                self.wait(10)?
            }
            if keys::modifiers_down() {
                return Err(invalid("请先松开触发修饰键"));
            }
        }
        self.check()?;
        if !target.active() {
            return Err(invalid("原窗口已切换，取消输入"));
        }
        Ok(())
    }
    fn input(&mut self, p: &Values, target: &Target) -> Result<Values> {
        let (mods, main) = parse_keys(get(p, "keys").ok_or_else(|| invalid("缺少按键"))?)?;
        let repeat = number(p, "repeat", 1)?;
        if !(1..=1000).contains(&repeat) {
            return Err(invalid("按键重复次数应为 1 至 1000"));
        }
        let hold = number(p, "holdms", -1)?;
        let pause = number(p, "interval", 1)?;
        for i in 0..repeat {
            if i > 0 {
                self.wait(pause)?
            }
            self.ready(target)?;
            for k in &mods {
                self.down(*k)?
            }
            for k in &main {
                self.ready(target)?;
                self.down(*k)?;
                self.wait(hold)?;
                self.release(&k.to_string())?;
            }
            for k in mods.iter().rev() {
                self.release(&k.to_string())?
            }
        }
        Ok(Values::new())
    }
    fn keyboard(&mut self, p: &Values, target: &Target) -> Result<Values> {
        let k = key(&text(p, "key", ""))?;
        match text(p, "type", "get_key_state").as_str() {
            "get_key_state" => {
                return as_map(
                    json!({"isDown":unsafe{GetAsyncKeyState(k.into())}<0,"isToggled":unsafe{GetKeyState(k.into())}&1!=0}),
                );
            }
            "key_down" | "key_keydown_v1" => {
                self.ready(target)?;
                self.down(k)?
            }
            "key_up" | "key_keyup_v1" => self.release(&k.to_string())?,
            _ => return Err(invalid("未知键盘操作")),
        }
        Ok(Values::new())
    }
    fn wait_key(&self, p: &Values) -> Result<Values> {
        let start = Instant::now();
        let limit = number(p, "maxwaitseconds", 0)?;
        let mode = text(p, "operation", "waitKeyDown");
        let names = text(p, "waitingkeys", "");
        let keys = names
            .split([',', '|', ';', ' '])
            .filter(|v| !v.is_empty())
            .map(|s| Ok((s.to_owned(), key(s)?)))
            .collect::<Result<Vec<_>>>()?;
        let modifiers = text(p, "modifierkeys", "")
            .split([',', '+'])
            .filter(|s| !s.is_empty())
            .map(key)
            .collect::<Result<Vec<_>>>()?;
        let down = |k: u16| unsafe { GetAsyncKeyState(k as i32) < 0 };
        if mode == "waitKeyDown" && keys.is_empty() {
            return Err(invalid("请明确填写要等待的按键"));
        }
        loop {
            if limit > 0 && start.elapsed() >= Duration::from_secs(limit as u64) {
                return Err(invalid("等待按键超时"));
            }
            self.wait(10)?;
            match mode.as_str() {
                "waitAllKeyUp" if !(8..=254).any(down) => return Ok(Values::new()),
                "waitKeyDown" if modifiers.iter().copied().all(down) => {
                    if let Some((name, k)) = keys.iter().find(|(_, v)| down(*v)) {
                        let then = Instant::now();
                        if flag(p, "waitkeyup") {
                            while down(*k) {
                                self.wait(8)?
                            }
                        }
                        return as_map(
                            json!({"keyValue":k,"keyCode":name,"holdTimeMs":then.elapsed().as_millis() as u64}),
                        );
                    }
                }
                "waitAllKeyUp" | "waitKeyDown" => {}
                _ => return Err(invalid("未知按键等待方式")),
            }
        }
    }
    fn mouse(&mut self, p: &Values, target: &Target) -> Result<Values> {
        let origin = self.origin.ok_or_else(|| invalid("没有触发位置"))?;
        let before = point()?;
        let kind = text(p, "type", "restore");
        let btn = text(p, "btn", "left").to_ascii_lowercase();
        let output = |pt: POINT| {
            as_map(json!({"mouseLocation":format!("{},{}",pt.x,pt.y),"mouseX":pt.x,"mouseY":pt.y}))
        };
        match kind.as_str() {
            "getMouseOriginPosition" => return output(origin),
            "getMouseCurrentPosition" => return output(before),
            _ => self.ready(target)?,
        }
        let click = |btn: &str| send(&[button(btn, false)?, button(btn, true)?]);
        let x = number(p, "x", 0)?;
        let y = number(p, "y", 0)?;
        match kind.as_str() {
            "restore" => place(origin)?,
            "move" => place(POINT {
                x: before.x.saturating_add(x),
                y: before.y.saturating_add(y),
            })?,
            "moveTo" => place(POINT { x, y })?,
            "moveToXy" => place(xy(&text(p, "xy", ""))?)?,
            "toWinTL" | "toWinTR" | "toWinBL" | "toWinBR" | "toWinCenter" | "moveToWinXy" => {
                let mut rc = Default::default();
                if unsafe { GetWindowRect(target.hwnd as _, &mut rc) } == 0 {
                    return Err(invalid("无法读取窗口范围"));
                }
                let pt = match kind.as_str() {
                    "toWinCenter" => POINT {
                        x: (rc.left + rc.right) / 2,
                        y: (rc.top + rc.bottom) / 2,
                    },
                    "moveToWinXy" => {
                        let pt = xy(&text(p, "xyforwin", ""))?;
                        POINT {
                            x: rc.left.saturating_add(pt.x),
                            y: rc.top.saturating_add(pt.y),
                        }
                    }
                    _ => POINT {
                        x: if kind.ends_with('R') {
                            rc.right - 1
                        } else {
                            rc.left
                        },
                        y: if kind.contains("WinB") {
                            rc.bottom - 1
                        } else {
                            rc.top
                        },
                    },
                };
                place(pt)?
            }
            "click" => click(&btn)?,
            "dbclick" => {
                click(&btn)?;
                self.wait(30)?;
                click(&btn)?
            }
            "down" => self.press(btn.clone(), button(&btn, false)?, button(&btn, true)?)?,
            "up" => self.release(&btn)?,
            "scroll" => {
                if y != 0 {
                    send(&[mouse_event(MOUSEEVENTF_WHEEL, y.saturating_mul(120) as u32)])?
                }
                if x != 0 {
                    send(&[mouse_event(
                        MOUSEEVENTF_HWHEEL,
                        x.saturating_mul(120) as u32,
                    )])?
                }
            }
            "ctrlDown" => self.down(VK_CONTROL)?,
            "ctrlUp" => self.release(&VK_CONTROL.to_string())?,
            "shiftDown" => self.down(VK_SHIFT)?,
            "shiftUp" => self.release(&VK_SHIFT.to_string())?,
            _ => return Err(invalid("暂不支持此鼠标操作")),
        }
        let result = point()?;
        match text(p, "extaction", "none").as_str() {
            "none" | "" => {}
            "leftDbClick" => {
                click("left")?;
                self.wait(30)?;
                click("left")?
            }
            b => click(b)?,
        }
        if flag(p, "restoremousepos") {
            place(before)?
        }
        output(result)
    }
    pub(crate) fn set_input_root(&mut self, root: Option<&Path>) {
        self.input_root = root.map(Path::to_path_buf);
    }
    pub(crate) fn execute(&mut self, runner: &str, p: &Values, target: &Target) -> Result<Values> {
        match runner {
            "inputscript" => inputscript::execute(self, p, target),
            "keyinput" => self.input(p, target),
            "keyoperation" => self.keyboard(p, target),
            "waitkeyboard" => self.wait_key(p),
            "mouse" => self.mouse(p, target),
            "getselectedfiles" | "getexplorerpath" => explorer(runner, p, target),
            "filetoclipboard" => {
                if flag(p, "usecut") {
                    return Err(invalid("只支持复制，不自动剪切文件"));
                }
                let mut entries = vec![];
                if let Some(Value::Array(items)) = get(p, "list") {
                    entries.extend(items.iter().map(string))
                }
                let single = text(p, "file", "");
                if !single.is_empty() {
                    entries.push(single)
                }
                if entries.is_empty()
                    || entries
                        .iter()
                        .any(|s| s.contains('\0') || !Path::new(s).is_absolute())
                {
                    return Err(invalid("需要完整的文件路径"));
                }
                let _clipboard = clipboard_win::Clipboard::new_attempts(10)
                    .map_err(|_| invalid("无法打开剪贴板"))?;
                clipboard_win::Setter::write_clipboard(
                    &clipboard_win::formats::FileList,
                    entries.as_slice(),
                )
                .map_err(|_| invalid("无法写入文件列表"))?;
                Ok(Values::new())
            }
            _ => Err(invalid("未知输入模块")),
        }
    }
}

// 只检查触发时的资源管理器窗口，避免模拟 Ctrl+C 改写用户剪贴板。
fn explorer(runner: &str, p: &Values, target: &Target) -> Result<Values> {
    use windows::{
        Win32::{
            System::{Com::*, Variant::VARIANT},
            UI::Shell::{IShellFolderViewDual, IShellWindows, IWebBrowser2, ShellWindows},
        },
        core::Interface,
    };
    if !target.app.eq_ignore_ascii_case("explorer.exe") || !target.active() {
        return Err(invalid("请在资源管理器的目标窗口触发"));
    }
    let op = text(
        p,
        "operation",
        if runner == "getselectedfiles" {
            "getSelection"
        } else {
            "getPath"
        },
    );
    if !matches!(op.as_str(), "getPath" | "getSelection") {
        return Err(invalid("资源管理器仅支持读取路径和选中项"));
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    let err = |_: windows::core::Error| invalid("无法读取资源管理器选中项");
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(err)?;
        let _guard = Apartment;
        let shells: IShellWindows =
            CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).map_err(err)?;
        let mut all = Vec::new();
        let mut active = Vec::new();
        for i in 0..shells.Count().map_err(err)? {
            let Ok(tab) = shells
                .Item(&VARIANT::from(i))
                .and_then(|dispatch| dispatch.cast::<IWebBrowser2>())
            else {
                continue;
            };
            let Ok(url) = tab.LocationURL() else { continue };
            let Some(path) = reqwest::Url::parse(&url.to_string())
                .ok()
                .and_then(|u| u.to_file_path().ok())
            else {
                continue;
            };
            all.push(path.to_string_lossy().into_owned());
            if tab.HWND().is_ok_and(|h| h.0 == target.hwnd) {
                active.push((path, tab))
            }
        }
        if active.len() != 1 {
            return Err(invalid(
                "无法唯一确定当前文件夹，请在单标签的资源管理器窗口中运行",
            ));
        }
        let (path, tab) = active.pop().unwrap();
        if runner == "getexplorerpath" {
            return as_map(json!({"output":path,"allPathList":all}));
        }
        let view: IShellFolderViewDual = tab.Document().and_then(|d| d.cast()).map_err(err)?;
        let items = view.SelectedItems().map_err(err)?;
        let mut files = Vec::new();
        let count = items.Count().map_err(err)?;
        if count > 10000 {
            return Err(invalid("选择的文件过多"));
        }
        for i in 0..count {
            let file = items
                .Item(&VARIANT::from(i))
                .and_then(|f| f.Path())
                .map_err(err)?;
            files.push(file.to_string());
        }
        match text(p, "sorttype", "Default").as_str() {
            "Default" | "Origin" => {}
            "FileName" => files.sort_by_cached_key(|s| s.to_lowercase()),
            _ => return Err(invalid("仅支持原序和文件名排序")),
        }
        let names = files
            .iter()
            .map(|s| {
                Path::new(s)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            })
            .collect::<Vec<_>>();
        as_map(
            json!({"files":files,"fileNames":names,"firstFile":files.first(),"firstFileName":names.first(),"fileCount":files.len()}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_quicker_keyboard_and_mouse_coordinates() {
        let a = json!({"CtrlKeys":[17,16],"Keys":[65,66]});
        assert_eq!(parse_keys(&a).unwrap(), (vec![17, 16], vec![65, 66]));
        assert_eq!(
            parse_keys(&Value::String(a.to_string())).unwrap(),
            parse_keys(&a).unwrap()
        );
        assert_eq!(
            parse_keys(&json!("Ctrl+Shift+A")).unwrap(),
            (vec![17, 16], vec![65])
        );
        assert_eq!(xy("-1920, 256").unwrap().x, -1920);
        assert!(button("other", false).is_err());
        assert!(parse_keys(&json!({"Keys":[500]})).is_err());
    }
    #[test]
    fn missing_target_blocks_input() {
        let opts = Options::default();
        let mut devices = Devices::new(&opts);
        let target = Target::default();
        for (op, params) in [
            ("keyinput", json!({"keys":"Alt+K"})),
            ("mouse", json!({"type":"click"})),
            ("getselectedfiles", json!({})),
            ("keyoperation", json!({"key":"ctrl","type":"key_up"})),
        ] {
            assert!(
                devices
                    .execute(op, params.as_object().unwrap(), &target)
                    .is_err()
            )
        }
        opts.cancel.store(true, Ordering::Relaxed);
        assert_eq!(devices.wait(1).unwrap_err().code, "CANCELLED");
    }
}
