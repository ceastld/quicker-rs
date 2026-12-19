use quicker_windows::keys::{self, Chord};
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
    UI::{
        Input::{KeyboardAndMouse::*, *},
        WindowsAndMessaging::*,
    },
};

pub const DEMO: &str = "builtin:ready";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub trigger: String,
    pub target: String,
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub param: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub bindings: Vec<Binding>,
}
impl Config {
    pub fn initial() -> Self {
        Self {
            bindings: ["Ctrl+Alt+F9", "Ctrl+Alt+Middle"]
                .map(|t| Binding {
                    trigger: t.into(),
                    target: DEMO.into(),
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
}
impl Trigger {
    pub fn parse(v: &str) -> Result<Self, String> {
        let (prefix, k) = v.rsplit_once('+').unwrap_or(("", v));
        let m = match k.trim().to_ascii_lowercase().as_str() {
            "middle" => Mouse::Middle,
            "x1" => Mouse::X1,
            "x2" => Mouse::X2,
            "wheelup" => Mouse::WheelUp,
            "wheeldown" => Mouse::WheelDown,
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
        Ok(Self::Mouse(m, mods))
    }
}

pub fn mouse(flags: u32, delta: i16, mods: u32) -> Option<Trigger> {
    let button = if flags & RI_MOUSE_MIDDLE_BUTTON_DOWN != 0 {
        Mouse::Middle
    } else if flags & RI_MOUSE_BUTTON_4_DOWN != 0 {
        Mouse::X1
    } else if flags & RI_MOUSE_BUTTON_5_DOWN != 0 {
        Mouse::X2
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
pub fn raw_mouse(lp: LPARAM) -> Option<Trigger> {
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
        let data = raw.data.mouse.Anonymous.Anonymous;
        if data.usButtonFlags == 0 {
            return None;
        }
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
        mouse(data.usButtonFlags as u32, data.usButtonData as i16, mods)
    }
}

pub struct Registrations {
    hwnd: HWND,
    keys: HashMap<Chord, i32>,
    mouse: bool,
    next: i32,
}
impl Registrations {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            keys: HashMap::new(),
            mouse: false,
            next: 1,
        }
    }
    pub fn resolve(&self, id: usize) -> Option<Trigger> {
        self.keys
            .iter()
            .find_map(|(&key, &i)| (i as usize == id).then_some(Trigger::Keyboard(key)))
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
            std::mem::swap(&mut self.keys, &mut fresh)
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
