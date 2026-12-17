use crate::config::{Action, Kind};
use gpui::{AssetSource, SharedString, Svg, prelude::*, px, rgb, svg};
use std::borrow::Cow;

pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let d = match path {
            "user" => "M16 7a4 4 0 1 1-8 0a4 4 0 1 1 8 0ZM4 21V19Q4 14 12 14Q20 14 20 19V21",
            "sync" => {
                "M6 17H5A4 4 0 0 1 4 9A7 7 0 0 1 18 8A5 5 0 0 1 19 17H18M12 10V21M8 17L12 21L16 17"
            }
            "mark" => "M19.5 11A8 8 0 1 0 16 18L20 21 M13 6L8 12H12L11 16L16 10H12Z",
            "add" => "M12 5V19M5 12H19",
            "close" => "M6 6L18 18M6 18L18 6",
            "config" => "M3 6H7M11 6H21M3 18H13M17 18H21M9 4a2 2 0 1 0 .01 0M15 16a2 2 0 1 0 .01 0",
            "left" => "M15 5L8 12L15 19",
            "right" => "M9 5L16 12L9 19",
            "find" => "M17 17L21 21M18 10.5a7.5 7.5 0 1 1-15 0a7.5 7.5 0 0 1 15 0Z",
            "copy" => {
                "M10 8H19Q21 8 21 10V19Q21 21 19 21H10Q8 21 8 19V10Q8 8 10 8ZM15 5V4Q15 2.5 13 2.5H5Q3 2.5 3 4.5V13Q3 15 5 15"
            }
            "paste" => {
                "M8 5H6Q4 5 4 7V19Q4 21 6 21H18Q20 21 20 19V7Q20 5 18 5H16M9 3H15Q16 3 16 4V7H8V4Q8 3 9 3ZM8 12H16M8 16H13"
            }
            "cut" => {
                "M9 6a3 3 0 1 1-6 0a3 3 0 1 1 6 0ZM9 18a3 3 0 1 1-6 0a3 3 0 1 1 6 0ZM8.5 8L20 20M8.5 16L20 4"
            }
            "undo" => "M8 5L3 10L8 15M4 10H14C19 10 21 13 21 19",
            "redo" => "M16 5L21 10L16 15M20 10H10C5 10 3 13 3 19",
            "capture" => {
                "M3 8V5Q3 3 5 3H8M16 3H19Q21 3 21 5V8M21 16V19Q21 21 19 21H16M8 21H5Q3 21 3 19V16M9 12H15M12 9V15"
            }
            "history" => "M4 4V9H9M4 9A9 9 0 1 1 4 16M12 7V12L15 14",
            "desktop" => "M4 4H20Q22 4 22 6V15Q22 17 20 17H4Q2 17 2 15V6Q2 4 4 4ZM12 17V21M8 21H16",
            "activity" => "M3 12H7L10 4L14 20L17 12H21",
            "folder" => "M2 6Q2 4 4 4H9L12 7H19Q21 7 21 9V18Q21 20 19 20H4Q2 20 2 18ZM3 10H20",
            "note" => {
                "M7 3H17Q20 3 20 6V15L14 21H7Q4 21 4 18V6Q4 3 7 3ZM14 21V15H20M8 8H16M8 12H13"
            }
            "calc" => {
                "M7 2H17Q20 2 20 5V19Q20 22 17 22H7Q4 22 4 19V5Q4 2 7 2ZM8 7H16M8 12H8.1M12 12H12.1M16 12V17M8 17H8.1M12 17H12.1"
            }
            "settings" => {
                "M9 3L10 1.8H14L15 4L17 5L19.5 4.8L22 9L20 11V13L22 15L19.5 19.2L17 19L15 20L14 22H10L9 20L7 19L4.5 19.2L2 15L4 13V11L2 9L4.5 4.8L7 5L9 4ZM16 12a4 4 0 1 1-8 0a4 4 0 1 1 8 0"
            }
            "save" => "M4 3H16L21 8V21H3V3ZM8 3V9H15V3M8 20V14H16V20",
            "text" => "M4 7V4H20V7M12 4V20M8 20H16",
            "keys" => {
                "M4 5H20Q22 5 22 7V17Q22 19 20 19H4Q2 19 2 17V7Q2 5 4 5ZM6 10H6.1M10 10H10.1M14 10H14.1M18 10H18.1M8 15H16"
            }
            "open" => "M11 4H5Q3 4 3 6V19Q3 21 5 21H18Q20 21 20 19V14M13 3H21V11M21 3L10 14",
            _ => return Ok(None),
        };
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path d="{d}" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
        );
        Ok(Some(Cow::Owned(svg.into_bytes())))
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(vec![])
    }
}

pub fn icon(name: &'static str, color: u32, size: f32) -> Svg {
    svg().path(name).size(px(size)).text_color(rgb(color))
}

pub fn action_icon(action: &Action) -> Svg {
    const TEAL: u32 = 0x00796F;
    const BLUE: u32 = 0x3164C6;
    const PURPLE: u32 = 0x7353BE;
    const ORANGE: u32 = 0xBA5A17;
    let (path, color) = match action.kind {
        Kind::Keys => match action.value.to_ascii_lowercase().as_str() {
            "ctrl+c" => ("copy", TEAL),
            "ctrl+v" => ("paste", TEAL),
            "ctrl+x" => ("cut", TEAL),
            "ctrl+z" => ("undo", TEAL),
            "win+shift+s" => ("capture", PURPLE),
            "win+v" => ("history", PURPLE),
            "win+d" => ("desktop", PURPLE),
            "ctrl+shift+esc" => ("activity", PURPLE),
            "ctrl+f" => ("find", TEAL),
            "ctrl+s" => ("save", TEAL),
            "ctrl+y" => ("redo", TEAL),
            "ctrl+tab" => ("right", BLUE),
            "ctrl+shift+tab" => ("left", BLUE),
            "ctrl+t" => ("add", BLUE),
            "ctrl+shift+t" => ("history", BLUE),
            _ => ("keys", TEAL),
        },
        Kind::Open => match action.value.to_ascii_lowercase().as_str() {
            "explorer.exe" => ("folder", ORANGE),
            "notepad.exe" => ("note", BLUE),
            "calc.exe" => ("calc", BLUE),
            "ms-settings:" => ("settings", BLUE),
            _ => ("open", BLUE),
        },
        Kind::Text => ("text", ORANGE),
        Kind::Flow => ("activity", TEAL),
    };
    icon(path, color, 26.)
}
