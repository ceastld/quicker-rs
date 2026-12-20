//! 触发器语法由管理界面和常驻执行器共享，注册及事件处理保留在执行器。
use crate::keys::{self, Chord};

pub const MAX_SEGMENTS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gesture {
    Stroke([u8; MAX_SEGMENTS]),
    Double,
    Hold,
}

impl Gesture {
    pub fn parse(value: &str) -> Result<Self, String> {
        let code = value.trim().to_ascii_uppercase();
        match code.as_str() {
            "DOUBLE" => return Ok(Self::Double),
            "HOLD" => return Ok(Self::Hold),
            _ => {}
        }
        if !(1..=MAX_SEGMENTS).contains(&code.len())
            || !code.bytes().all(|b| b"UDLR".contains(&b))
            || code.as_bytes().windows(2).any(|w| w[0] == w[1])
        {
            return Err("手势请填 Double、Hold 或 1～8 段 UDLR 方向，相邻方向不能重复".into());
        }
        let mut directions = [0; MAX_SEGMENTS];
        directions[..code.len()].copy_from_slice(code.as_bytes());
        Ok(Self::Stroke(directions))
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
