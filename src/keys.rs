use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub modifiers: u32,
    pub key: u16,
}

const MODIFIERS: [(u32, u16); 4] = [
    (MOD_CONTROL, VK_CONTROL),
    (MOD_ALT, VK_MENU),
    (MOD_SHIFT, VK_SHIFT),
    (MOD_WIN, VK_LWIN),
];

pub fn parse(value: &str) -> Result<Chord, String> {
    let mut parts = value.split('+').map(|s| s.trim().to_ascii_lowercase());
    let key = parts.next_back().unwrap_or_default();
    let mut modifiers = 0;
    for part in parts {
        let flag = match part.as_str() {
            "ctrl" => MOD_CONTROL,
            "shift" => MOD_SHIFT,
            "alt" => MOD_ALT,
            "win" => MOD_WIN,
            _ => return Err(format!("未知修饰键「{part}」")),
        };
        if modifiers & flag != 0 {
            return Err("修饰键重复".into());
        }
        modifiers |= flag;
    }
    let key = match key.as_str() {
        "space" => VK_SPACE,
        "tab" => VK_TAB,
        "enter" => VK_RETURN,
        "esc" | "escape" => VK_ESCAPE,
        "backspace" => VK_BACK,
        "delete" | "del" => VK_DELETE,
        "insert" => VK_INSERT,
        "home" => VK_HOME,
        "end" => VK_END,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "pageup" => VK_PRIOR,
        "pagedown" => VK_NEXT,
        "-" => VK_OEM_MINUS,
        "=" => VK_OEM_PLUS,
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
            s.as_bytes()[0].to_ascii_uppercase() as u16
        }
        s => match s.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
            Some(n @ 1..=24) => VK_F1 + n - 1,
            _ => return Err("快捷键格式错误，例如 Ctrl+Shift+S".into()),
        },
    };
    Ok(Chord { modifiers, key })
}

pub(crate) fn input(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

pub fn shortcut(chord: Chord) -> Vec<INPUT> {
    let keys: Vec<_> = MODIFIERS
        .iter()
        .filter_map(|(mask, vk)| (chord.modifiers & mask != 0).then_some(*vk))
        .chain([chord.key])
        .collect();
    let event = |&vk: &u16, flags| {
        let extended = matches!(vk, VK_LWIN | VK_DELETE | VK_INSERT | VK_PRIOR..=VK_DOWN);
        input(
            vk,
            0,
            if extended {
                flags | KEYEVENTF_EXTENDEDKEY
            } else {
                flags
            },
        )
    };
    keys.iter()
        .map(|k| event(k, 0))
        .chain(keys.iter().rev().map(|k| event(k, KEYEVENTF_KEYUP)))
        .collect()
}

pub fn text(value: &str) -> Vec<INPUT> {
    value
        .replace("\r\n", "\n")
        .encode_utf16()
        .flat_map(|unit| {
            let (vk, scan, flags) = match unit {
                10 | 13 => (VK_RETURN, 0, 0),
                9 => (VK_TAB, 0, 0),
                _ => (0, unit, KEYEVENTF_UNICODE),
            };
            [
                input(vk, scan, flags),
                input(vk, scan, flags | KEYEVENTF_KEYUP),
            ]
        })
        .collect()
}

pub fn modifiers_down() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .into_iter()
        .any(|vk| unsafe { GetAsyncKeyState(vk as i32) < 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_and_release_in_reverse() {
        let events = shortcut(parse(" ctrl + Shift + F10 ").unwrap());
        let keys: Vec<_> = events
            .iter()
            .map(|e| unsafe { e.Anonymous.ki.wVk })
            .collect();
        assert_eq!(
            keys,
            [VK_CONTROL, VK_SHIFT, VK_F10, VK_F10, VK_SHIFT, VK_CONTROL]
        );
        assert!(
            events[3..]
                .iter()
                .all(|e| unsafe { e.Anonymous.ki.dwFlags & KEYEVENTF_KEYUP != 0 })
        );
    }
    #[test]
    fn rejects_bad_chords() {
        for bad in ["", "Ctrl+", "A+B", "Win+F25", "Ctrl+Ctrl+S", "Ctrl+Alt"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn unicode_and_line_break() {
        let events = text("中🦀\r\n");
        assert_eq!(events.len(), 8);
        assert_eq!(unsafe { events[6].Anonymous.ki.wVk }, VK_RETURN);
    }
}
