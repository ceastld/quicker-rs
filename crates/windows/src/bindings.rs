use crate::gestures::{Gesture, Options, Origin, Tracker};
use quicker_windows::{
    desktop::Target,
    keys::{self, Chord},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::Path,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*,
    System::SystemInformation::GetTickCount64,
    UI::{
        Input::{KeyboardAndMouse::*, *},
        WindowsAndMessaging::*,
    },
};

pub const DEMO: &str = "builtin:ready";
pub const PANEL: &str = "builtin:panel";
pub const GESTURE_TIMER: usize = 2;

pub use quicker_windows::bridge::Binding;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub bindings: Vec<Binding>,
}
impl Config {
    // 仅为没有 triggers.json 的新配置选择可注册的示例。每次尝试由
    // Registrations::apply 整组注册，失败不会覆盖当前注册。
    pub fn available_defaults(
        mut install: impl FnMut(&Self) -> Result<(), String>,
    ) -> Result<Self, String> {
        let mut last_error = String::new();
        for panel in ["Ctrl+Alt+Q", "Ctrl+Alt+F8", ""] {
            for include_demo in [true, false] {
                let mut config = Self::initial();
                config.bindings.retain_mut(|b| {
                    if b.target == PANEL {
                        b.trigger = panel.into();
                        !panel.is_empty()
                    } else {
                        include_demo || b.trigger != "Ctrl+Alt+F9"
                    }
                });
                match install(&config) {
                    Ok(()) => return Ok(config),
                    Err(e) => last_error = e,
                }
            }
        }
        Err(last_error)
    }
    pub fn initial() -> Self {
        Self {
            bindings: [
                ("Ctrl+Alt+F9", DEMO),
                ("Ctrl+Alt+Middle", DEMO),
                ("Ctrl+Alt+Q", PANEL),
            ]
            .map(|(t, key)| Binding {
                trigger: t.into(),
                target: key.into(),
                app: String::new(),
                param: String::new(),
            })
            .to_vec(),
        }
    }
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::initial()),
            Err(e) => return Err(e.to_string()),
        };
        let cfg: Self = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("triggers.json 格式错误 · {e}"))?;
        cfg.validate()?;
        Ok(cfg)
    }
    pub fn validate(&self) -> Result<(), String> {
        let mut unique = HashSet::new();
        if self.bindings.len() > 512 {
            return Err("触发绑定超过 512 个".into());
        }
        for b in &self.bindings {
            if b.target.is_empty() || b.app.contains(['\\', '/', '\0']) || b.param.contains('\0') {
                return Err("请检查动作和进程名，进程只填如 notepad.exe 的文件名".into());
            }
            let key = Trigger::parse(&b.trigger)?;
            if !unique.insert((key, b.app.to_ascii_lowercase())) {
                return Err(format!("触发重复 · {}", b.trigger));
            }
        }
        Ok(())
    }
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let save = || -> std::io::Result<()> {
            let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
            serde_json::to_writer_pretty(&mut tmp, self)?;
            writeln!(tmp)?;
            tmp.as_file().sync_all()?;
            tmp.persist(path)?;
            Ok(())
        };
        save().map_err(|e| format!("无法保存触发配置 · {e}"))
    }
    pub fn matching(&self, key: Trigger, app: &str) -> Option<usize> {
        self.bindings
            .iter()
            .position(|b| b.app.eq_ignore_ascii_case(app) && Trigger::parse(&b.trigger) == Ok(key))
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum Mouse {
    Right,
    Middle,
    X1,
    X2,
    WheelUp,
    WheelDown,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum Trigger {
    Keyboard(Chord),
    Mouse(Mouse, u32),
    Gesture(Mouse, u32, Gesture),
}
impl Trigger {
    pub fn parse(v: &str) -> Result<Self, String> {
        let (v, gesture) = match v.split_once(':') {
            Some((v, code)) => (v, Some(Gesture::parse(code)?)),
            None => (v, None),
        };
        let (prefix, k) = v.rsplit_once('+').unwrap_or(("", v));
        let m = match k.trim().to_ascii_lowercase().as_str() {
            "rbutton" => Mouse::Right,
            "right" if gesture.is_some() => Mouse::Right,
            "middle" => Mouse::Middle,
            "x1" => Mouse::X1,
            "x2" => Mouse::X2,
            "wheelup" if gesture.is_none() => Mouse::WheelUp,
            "wheeldown" if gesture.is_none() => Mouse::WheelDown,
            _ if gesture.is_some() => return Err("手势按键只支持 Right、Middle、X1、X2".into()),
            _ => {
                let chord = keys::parse(v)?;
                if chord.modifiers == 0 {
                    return Err("全局快捷键至少需要一个修饰键".into());
                }
                return Ok(Self::Keyboard(chord));
            }
        };
        let mods = if !v.contains('+') {
            0
        } else {
            keys::parse(&format!("{prefix}+A"))?.modifiers
        };
        Ok(match gesture {
            Some(g) => Self::Gesture(m, mods, g),
            None => Self::Mouse(m, mods),
        })
    }
}

pub fn mouse(flags: u32, delta: i16, mods: u32) -> Option<Trigger> {
    let button = if flags & RI_MOUSE_MIDDLE_BUTTON_DOWN != 0 {
        Mouse::Middle
    } else if flags & RI_MOUSE_BUTTON_4_DOWN != 0 {
        Mouse::X1
    } else if flags & RI_MOUSE_BUTTON_5_DOWN != 0 {
        Mouse::X2
    } else if flags & RI_MOUSE_RIGHT_BUTTON_DOWN != 0 {
        Mouse::Right
    } else if flags & RI_MOUSE_WHEEL != 0 && delta != 0 {
        if delta > 0 {
            Mouse::WheelUp
        } else {
            Mouse::WheelDown
        }
    } else {
        return None;
    };
    Some(Trigger::Mouse(button, mods))
}
fn modifiers() -> u32 {
    unsafe {
        let mut mods = 0;
        for (flag, vk) in [
            (MOD_CONTROL, VK_CONTROL),
            (MOD_SHIFT, VK_SHIFT),
            (MOD_ALT, VK_MENU),
            (MOD_WIN, VK_LWIN),
            (MOD_WIN, VK_RWIN),
        ] {
            if GetAsyncKeyState(vk as i32) < 0 {
                mods |= flag
            }
        }
        mods
    }
}

fn released(flags: u32, button: Mouse) -> bool {
    let bit = match button {
        Mouse::Right => RI_MOUSE_RIGHT_BUTTON_UP,
        Mouse::Middle => RI_MOUSE_MIDDLE_BUTTON_UP,
        Mouse::X1 => RI_MOUSE_BUTTON_4_UP,
        Mouse::X2 => RI_MOUSE_BUTTON_5_UP,
        _ => return false,
    };
    flags & bit != 0
}

pub struct Registrations {
    hwnd: HWND,
    keys: HashMap<Chord, i32>,
    mouse: bool,
    buttons: HashMap<(Mouse, u32), Vec<Option<Gesture>>>,
    tracker: Tracker,
    last_cursor: POINT,
    timer: bool,
    next: i32,
}
impl Registrations {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            keys: HashMap::new(),
            mouse: false,
            buttons: HashMap::new(),
            tracker: Tracker::default(),
            last_cursor: POINT::default(),
            timer: false,
            next: 1,
        }
    }
    pub fn resolve(&self, id: usize) -> Option<Trigger> {
        self.keys
            .iter()
            .find_map(|(&key, &i)| (i as usize == id).then_some(Trigger::Keyboard(key)))
    }
    fn schedule(&mut self) {
        unsafe {
            if self.timer {
                KillTimer(self.hwnd, GESTURE_TIMER);
                self.timer = false;
            }
            if let Some(deadline) = self.tracker.deadline() {
                let ms = deadline.saturating_sub(GetTickCount64()).max(1) as u32;
                self.timer = SetTimer(self.hwnd, GESTURE_TIMER, ms, None) != 0;
                if !self.timer {
                    self.tracker = Tracker::default()
                }
            }
        }
    }
    pub fn mouse_timer(&mut self) -> Option<Trigger> {
        if !self.timer {
            return None;
        }
        let result = unsafe {
            self.tracker
                .tick(GetForegroundWindow() as isize, GetTickCount64())
        };
        self.schedule();
        result
    }
    pub fn raw_mouse(
        &mut self,
        lp: LPARAM,
        enabled: impl Fn(Trigger, &str) -> bool,
    ) -> Option<Trigger> {
        if !self.mouse {
            return None;
        }
        unsafe {
            let mut raw = RAWINPUT::default();
            let mut size = size_of::<RAWINPUT>() as u32;
            let n = GetRawInputData(
                lp as _,
                RID_INPUT,
                (&mut raw as *mut RAWINPUT).cast(),
                &mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            );
            if n == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE {
                return None;
            }
            let device = raw.header.hDevice as isize;
            let data = raw.data.mouse;
            let buttons = data.Anonymous.Anonymous;
            let flags = buttons.usButtonFlags as u32;
            if let Some(origin) = self.tracker.active()
                && device == origin.device
            {
                let (dx, dy) = if data.usFlags & MOUSE_MOVE_ABSOLUTE != 0 {
                    let previous = self.last_cursor;
                    GetCursorPos(&mut self.last_cursor);
                    (
                        self.last_cursor.x - previous.x,
                        self.last_cursor.y - previous.y,
                    )
                } else {
                    (data.lLastX, data.lLastY)
                };
                let now = GetTickCount64();
                self.tracker.motion(device, now, dx, dy);
                if released(flags, origin.button) {
                    let result = self.tracker.release(
                        device,
                        origin.button,
                        GetForegroundWindow() as isize,
                        now,
                        GetDoubleClickTime() as u64,
                    );
                    self.schedule();
                    return result;
                }
            }
            if flags == 0 {
                return None;
            }
            let mods = modifiers();
            let key = mouse(flags, buttons.usButtonData as i16, mods)?;
            let Trigger::Mouse(button, _) = key else {
                return None;
            };
            let candidates = self.buttons.get(&(button, mods))?;
            if candidates.iter().all(Option::is_none) {
                return Some(key);
            }
            if self.tracker.active().is_some() {
                return None;
            }
            // 仅在已绑定手势的按钮按下时检查前台进程，移动消息不做进程查询。
            let target = Target::current();
            let window = GetForegroundWindow() as isize;
            if window == 0 || !target.active() {
                return None;
            }
            let mut options = Options::default();
            for &gesture in candidates {
                let trigger = gesture.map_or(key, |g| Trigger::Gesture(button, mods, g));
                if enabled(trigger, &target.app) {
                    options.add(gesture);
                }
            }
            if !options.needs_tracking() {
                return options.single.then_some(key);
            }
            if GetCursorPos(&mut self.last_cursor) == 0 {
                return None;
            }
            let origin = Origin {
                button,
                modifiers: mods,
                device,
                window,
            };
            let radius = (
                GetSystemMetrics(SM_CXDOUBLECLK) as u32 / 2,
                GetSystemMetrics(SM_CYDOUBLECLK) as u32 / 2,
            );
            let previous = self.tracker.down(
                origin,
                options,
                GetTickCount64(),
                (self.last_cursor.x, self.last_cursor.y),
                radius,
            );
            self.schedule();
            previous
        }
    }
    fn observe(&mut self, on: bool) -> Result<(), String> {
        if self.mouse == on {
            return Ok(());
        }
        let d = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 2,
            dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
            hwndTarget: if on { self.hwnd } else { null_mut() },
        };
        if unsafe { RegisterRawInputDevices(&d, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
            return Err("无法注册原始鼠标输入".into());
        }
        self.mouse = on;
        Ok(())
    }
    // 先尝试新键；若有冲突，只撤销本轮新增的注册，旧绑定仍然有效。
    pub fn apply(&mut self, wanted: &[(Trigger, String)]) -> Result<(), String> {
        let mut fresh = HashMap::new();
        let mut mouse = false;
        let update = (|| {
            for (t, name) in wanted {
                let Trigger::Keyboard(key) = t else {
                    mouse = true;
                    continue;
                };
                if fresh.contains_key(key) {
                    continue;
                }
                let id = if let Some(id) = self.keys.get(key) {
                    *id
                } else {
                    let id = self.next;
                    self.next = self.next % 0xbffe + 1;
                    if unsafe {
                        RegisterHotKey(self.hwnd, id, key.modifiers | MOD_NOREPEAT, key.key.into())
                    } == 0
                    {
                        return Err(format!("快捷键 {name} 被占用或不可用，请换一个组合"));
                    }
                    id
                };
                fresh.insert(*key, id);
            }
            self.observe(mouse)
        })();
        if update.is_ok() {
            std::mem::swap(&mut self.keys, &mut fresh);
            self.tracker = Tracker::default();
            self.schedule();
            self.buttons.clear();
            for &(trigger, _) in wanted {
                let (key, gesture) = match trigger {
                    Trigger::Mouse(button, mods) => ((button, mods), None),
                    Trigger::Gesture(button, mods, g) => ((button, mods), Some(g)),
                    Trigger::Keyboard(_) => continue,
                };
                let list = self.buttons.entry(key).or_default();
                if !list.contains(&gesture) {
                    list.push(gesture)
                }
            }
        }
        for (k, id) in fresh {
            if !self.keys.contains_key(&k) {
                unsafe {
                    UnregisterHotKey(self.hwnd, id);
                }
            }
        }
        update
    }
}
impl Drop for Registrations {
    fn drop(&mut self) {
        let _ = self.apply(&[]);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn occupied_defaults_keep_other_triggers_and_never_mutate_the_template() {
        let used = |blocked: &[&str]| {
            Config::available_defaults(|c| {
                if c.bindings
                    .iter()
                    .any(|b| blocked.contains(&b.trigger.as_str()))
                {
                    Err("busy".into())
                } else {
                    Ok(())
                }
            })
            .unwrap()
            .bindings
            .into_iter()
            .map(|b| b.trigger)
            .collect::<Vec<_>>()
        };
        assert_eq!(
            used(&["Ctrl+Alt+Q"]),
            ["Ctrl+Alt+F9", "Ctrl+Alt+Middle", "Ctrl+Alt+F8"]
        );
        assert_eq!(used(&["Ctrl+Alt+F9"]), ["Ctrl+Alt+Middle", "Ctrl+Alt+Q"]);
        assert_eq!(
            used(&["Ctrl+Alt+Q", "Ctrl+Alt+F8", "Ctrl+Alt+F9"]),
            ["Ctrl+Alt+Middle"]
        );
        assert_eq!(used(&[]), ["Ctrl+Alt+F9", "Ctrl+Alt+Middle", "Ctrl+Alt+Q"]);
    }
    use super::*;
    #[test]
    fn mouse_keys_and_duplicates() {
        for (key, flag, d) in [
            ("Middle", RI_MOUSE_MIDDLE_BUTTON_DOWN, 0),
            ("X1", RI_MOUSE_BUTTON_4_DOWN, 0),
            ("X2", RI_MOUSE_BUTTON_5_DOWN, 0),
            ("WheelDown", RI_MOUSE_WHEEL, -120),
            ("WheelUp", RI_MOUSE_WHEEL, 120),
        ] {
            assert_eq!(
                mouse(flag, d, MOD_SHIFT),
                Some(Trigger::parse(&format!("Shift+{key}")).unwrap())
            );
        }
        assert!(mouse(RI_MOUSE_MIDDLE_BUTTON_UP, 0, 0).is_none());
        assert!(Trigger::parse("a").is_err());
        assert!(Trigger::parse("ctrl+ctrl+middle").is_err());
        let mut c = Config::initial();
        c.bindings[1].trigger = "alt+CTRL+f9".into();
        assert!(c.validate().is_err());
        c.bindings[1].app = "Editor.EXE".into();
        c.validate().unwrap();
        assert_eq!(
            c.matching(Trigger::parse("ctrl+alt+F9").unwrap(), "editor.exe"),
            Some(1)
        );
    }
    #[test]
    fn gesture_bindings_roundtrip_and_conflicts() {
        let make = |trigger: &str, app: &str| Binding {
            trigger: trigger.to_owned(),
            app: app.to_owned(),
            target: DEMO.into(),
            param: String::new(),
        };
        let mut config = Config {
            bindings: vec![
                make("Ctrl+Right:DR", ""),
                make("ctrl+rbutton:dr", "editor.exe"),
                make("Ctrl+Right", ""),
                make("Ctrl+RButton", ""),
                make("Ctrl+Right:Double", ""),
                make("Ctrl+Right:Hold", ""),
            ],
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("triggers.json");
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap().bindings, config.bindings);
        let key = Trigger::parse("CTRL+RIGHT:DR").unwrap();
        assert_eq!(config.matching(key, "Editor.EXE"), Some(1));
        assert_eq!(
            mouse(RI_MOUSE_RIGHT_BUTTON_DOWN, 0, MOD_CONTROL),
            Some(Trigger::parse("Ctrl+RButton").unwrap())
        );
        assert!(released(RI_MOUSE_RIGHT_BUTTON_UP, Mouse::Right));
        assert!(!released(RI_MOUSE_RIGHT_BUTTON_UP, Mouse::X2));
        config.bindings.push(make("Ctrl+Right:DR", "EDITOR.EXE"));
        assert!(config.validate().is_err());
    }
    #[test]
    fn failed_registration_preserves_working_hotkey() {
        use windows_sys::core::w;
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                w!("STATIC"),
                null_mut(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            );
            assert!(!hwnd.is_null());
            let a = Trigger::parse("Ctrl+Alt+F21").unwrap();
            let b = Trigger::parse("Ctrl+Alt+F22").unwrap();
            let mut reg = Registrations::new(hwnd);
            reg.apply(&[(a, "a".into()), (Trigger::Mouse(Mouse::X1, 0), "x".into())])
                .unwrap();
            assert!(reg.mouse);
            assert_ne!(
                RegisterHotKey(hwnd, 999, MOD_CONTROL | MOD_ALT, VK_F22.into()),
                0
            );
            assert!(reg.apply(&[(b, "b".into())]).is_err());
            assert_eq!(reg.resolve(1), Some(a));
            assert_eq!(
                RegisterHotKey(hwnd, 888, MOD_CONTROL | MOD_ALT, VK_F21.into()),
                0
            );
            drop(reg);
            assert_ne!(
                RegisterHotKey(hwnd, 888, MOD_CONTROL | MOD_ALT, VK_F21.into()),
                0
            );
            UnregisterHotKey(hwnd, 888);
            UnregisterHotKey(hwnd, 999);
            DestroyWindow(hwnd);
        }
    }
}
