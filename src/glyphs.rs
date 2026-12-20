//! 管理器和面板共用的单色图标。黑色只定义遮罩，前景色由 GPUI 按控件状态设置。
use gpui::{AssetSource, SharedString, Svg, prelude::*, px, rgb, svg};
use std::borrow::Cow;

pub struct Glyphs;

// 编译期拼接，避免在布局和绘制时重复构建 SVG 或读取磁盘。
macro_rules! glyphs {
    ($($name:literal => $shapes:literal),+ $(,)?) => {
        const NAMES:&[&str]=&[$($name),+];
        fn source(name:&str)->Option<&'static [u8]> {
            match name {
                $($name => Some(concat!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"#,
                    $shapes,
                    "</svg>"
                ).as_bytes()),)+
                _=>None,
            }
        }
    }
}

glyphs! {
    "maximize" => r#"<rect x="4.5" y="4.5" width="15" height="15" rx="1.8"/>"#,
    "restore" => r#"<path d="M8 7V4h12v12h-3"/><rect x="4" y="8" width="12" height="12" rx="1.4"/>"#,
    "up" => r#"<path d="M5 15.5L12 8.5L19 15.5"/>"#,
    "down" => r#"<path d="M5 8.5L12 15.5L19 8.5"/>"#,
    // 保留应用标记的开口圆弧、斜尾和闪电，使用背景色承载底板。
    "logo" => r#"<path d="M20.4 10.5A8.9 8.9 0 1 0 16 19l4.4 3"/><path stroke="none" fill="black" d="M13.8 4.2 6.5 13h4.7l-1.4 5.7 7.2-8.8h-4.6z"/>"#,
    "grid" => r#"<rect x="3" y="3" width="7" height="7" rx="2"/><rect x="14" y="3" width="7" height="7" rx="2"/><rect x="3" y="14" width="7" height="7" rx="2"/><rect x="14" y="14" width="7" height="7" rx="2"/>"#,
    "search" => r#"<circle cx="10.6" cy="10.6" r="7.4"/><path d="m16 16 5 5"/>"#,
    "keyboard" => r#"<rect x="2" y="5" width="20" height="14" rx="3"/><path d="M6 9h.1M10 9h.1M14 9h.1M18 9h.1M6 12h.1M10 12h.1M14 12h.1M18 12h.1M8 15.3h8"/>"#,
    "mouse" => r#"<rect x="5.2" y="2" width="13.6" height="20" rx="6.8"/><path d="M12 6v3.4M5.3 12h13.4"/>"#,
    "bolt" => r#"<path d="M13.7 2 4 13.5h7L10.1 22 20 10.2h-7.3z"/>"#,
    "chevron-right" => r#"<path d="m9 5.7 6.3 6.3L9 18.3"/>"#,
    "chevron-left" => r#"<path d="m15 5.7-6.3 6.3 6.3 6.3"/>"#,
    "chevron-down" => r#"<path d="m5.7 9 6.3 6.3L18.3 9"/>"#,
    "arrow-up-right" => r#"<path d="M6 18 18 6M6.5 6H18v11.5"/>"#,
    "plus" => r#"<path d="M12 4v16M4 12h16"/>"#,
    "minus" => r#"<path d="M4 12h16"/>"#,
    "close" => r#"<path d="m5.6 5.6 12.8 12.8M18.4 5.6 5.6 18.4"/>"#,
    "pause" => r#"<rect x="5" y="4" width="4.4" height="16" rx="1.3"/><rect x="14.6" y="4" width="4.4" height="16" rx="1.3"/>"#,
    "play" => r#"<path d="M6.2 5.1c0-1.2 1.2-1.9 2.2-1.3L20 10.7c1 .6 1 2 0 2.6L8.4 20.2c-1 .6-2.2-.1-2.2-1.3z"/>"#,
    "settings" => r#"<path d="M10.1 2.4h3.8l.7 2.3 2.3 1.4 2.4-.5 1.9 3.3-1.7 1.8v2.6l1.7 1.8-1.9 3.3-2.4-.5-2.3 1.4-.7 2.3h-3.8l-.7-2.3-2.3-1.4-2.4.5-1.9-3.3 1.7-1.8v-2.6L2.8 8.9l1.9-3.3 2.4.5 2.3-1.4z"/><circle cx="12" cy="12" r="3.2"/>"#,
    "folder" => r#"<path d="M2.5 6.2A2.2 2.2 0 0 1 4.7 4H9l3 3h7.3a2.2 2.2 0 0 1 2.2 2.2v8.6a2.2 2.2 0 0 1-2.2 2.2H4.7a2.2 2.2 0 0 1-2.2-2.2zM3 10.3h18"/>"#,
    "refresh" => r#"<path d="M20.7 4v5.6h-5.6M3.3 20v-5.6h5.6M20.2 9.3A8.6 8.6 0 0 0 4.4 8M3.8 14.7A8.6 8.6 0 0 0 19.6 16"/>"#,
    "cloud" => r#"<path d="M6.5 19a4.6 4.6 0 0 1-.9-9.1A6.8 6.8 0 0 1 18.9 9a5.2 5.2 0 0 1-1.2 10z"/>"#,
    "user" => r#"<circle cx="12" cy="7.1" r="4"/><path d="M4.3 21v-1.2c0-3.4 3.2-5.2 7.7-5.2s7.7 1.8 7.7 5.2V21"/>"#,
    "import" => r#"<path d="M12 2.8v12.4m-5-5 5 5 5-5M3.3 15.5v3.3A2.2 2.2 0 0 0 5.5 21h13a2.2 2.2 0 0 0 2.2-2.2v-3.3"/>"#,
    "trash" => r#"<path d="M3 6h18M9 6V3h6v3M5.5 6l.9 13a2 2 0 0 0 2 2h7.2a2 2 0 0 0 2-2l.9-13M10 10.2V17m4-6.8V17"/>"#,
    "edit" => r#"<path d="m4.6 15.2 11.7-11.7a2.2 2.2 0 0 1 3.1 0l1.1 1.1a2.2 2.2 0 0 1 0 3.1L8.8 19.4 3 21zM14 6l4 4M13.5 21H21"/>"#,
    "check" => r#"<path d="m3.5 12.5 5.4 5.4L20.5 6.3"/>"#,
    "code" => r#"<path d="m7 7-5 5 5 5M17 7l5 5-5 5M14.2 3.5l-4.4 17"/>"#,
    "command" => r#"<path d="M9 9H6a3 3 0 1 1 3-3v12a3 3 0 1 1-3-3h12a3 3 0 1 1-3 3V6a3 3 0 1 1 3 3H9z"/>"#,
    "copy" => r#"<rect x="8.3" y="8.3" width="12.7" height="12.7" rx="2.5"/><path d="M4.8 15.6A2.4 2.4 0 0 1 3 13.3V5.5A2.5 2.5 0 0 1 5.5 3h7.8a2.4 2.4 0 0 1 2.3 1.8"/>"#,
    "paste" => r#"<rect x="7.7" y="2.4" width="7.6" height="4.3" rx="1.5"/><path d="M7.7 4.5H5.4a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h1.8M15.3 4.5H17a2 2 0 0 1 2 2V7M10 12a1.5 1.5 0 0 1 1.5-1.5H17l4 4v6a1.5 1.5 0 0 1-1.5 1.5h-8a1.5 1.5 0 0 1-1.5-1.5zM17 11v3.5h3.5"/>"#,
    "cut" => r#"<circle cx="6" cy="6.3" r="3.2"/><circle cx="6" cy="17.7" r="3.2"/><path d="M8.4 8.4 21 20M8.4 15.6 21 4"/>"#,
    "undo" => r#"<path d="M8.7 4.8 3 10.5l5.7 5.7M3.7 10.5H13c5.8 0 8 3.7 8 8.7"/>"#,
    "redo" => r#"<path d="m15.3 4.8 5.7 5.7-5.7 5.7M20.3 10.5H11c-5.8 0-8 3.7-8 8.7"/>"#,
    "camera" => r#"<path d="M4.5 7H7l1.8-3h6.4L17 7h2.5A2.5 2.5 0 0 1 22 9.5v8a2.5 2.5 0 0 1-2.5 2.5h-15A2.5 2.5 0 0 1 2 17.5v-8A2.5 2.5 0 0 1 4.5 7z"/><circle cx="12" cy="13" r="3.7"/>"#,
    "clipboard" => r#"<rect x="8" y="2.5" width="8" height="4.5" rx="1.5"/><path d="M8 4.5H6.3A2.3 2.3 0 0 0 4 6.8v12.4a2.3 2.3 0 0 0 2.3 2.3h11.4a2.3 2.3 0 0 0 2.3-2.3V6.8a2.3 2.3 0 0 0-2.3-2.3H16M8.5 12h7M8.5 16h4.2"/>"#,
    "monitor" => r#"<rect x="2.3" y="3.7" width="19.4" height="13.3" rx="2.3"/><path d="M12 17v3.5M8 20.5h8"/>"#,
    "activity" => r#"<path d="M2 12h4.5L10 4l4 16 3.5-8H22"/>"#,
    "note" => r#"<path d="M6.3 3h11.4A3.3 3.3 0 0 1 21 6.3V15l-6 6H6.3A3.3 3.3 0 0 1 3 17.7V6.3A3.3 3.3 0 0 1 6.3 3zM14.5 20.5v-4a2 2 0 0 1 2-2h4M7.5 8h9M7.5 12H12"/>"#,
    "calculator" => r#"<rect x="4.4" y="2.2" width="15.2" height="19.6" rx="2.8"/><path d="M8.3 6.6h7.4M8.3 11h.1m3.5 0h.1m3.5 0h.1M8.3 14.5h.1m3.5 0h.1m3.5 0V18M8.3 18h.1m3.5 0h.1"/>"#,
    "save" => r#"<path d="M5.5 3H16l5 5v10.5a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 18.5v-13A2.5 2.5 0 0 1 5.5 3zM8 3v6h7V3M7.5 21v-6a1 1 0 0 1 1-1h7a1 1 0 0 1 1 1v6"/>"#,
    "clock" => r#"<circle cx="12" cy="12" r="9.3"/><path d="M12 6.5V12l3.8 2.3"/>"#,
    "globe" => r#"<circle cx="12" cy="12" r="9.5"/><ellipse cx="12" cy="12" rx="4" ry="9.5"/><path d="M2.5 12h19"/>"#,
    "star" => r#"<path d="m12 2.6 3 6 6.6 1-4.8 4.7 1.1 6.6L12 17.8l-5.9 3.1 1.1-6.6-4.8-4.7 6.6-1z"/>"#,
    "terminal" => r#"<rect x="2.3" y="4" width="19.4" height="16" rx="3"/><path d="m6.5 9 3.3 3-3.3 3M13 15h4.5"/>"#,
    "link" => r#"<path d="m9 15 6-6M9.2 6.9l2.8-2.8a5.6 5.6 0 0 1 7.9 7.9l-2.8 2.8m-2.3 2.3L12 19.9A5.6 5.6 0 0 1 4.1 12l2.8-2.8"/>"#,
    "more" => r#"<g stroke="none" fill="black"><circle cx="5" cy="12" r="1.6"/><circle cx="12" cy="12" r="1.6"/><circle cx="19" cy="12" r="1.6"/></g>"#,
    "filter" => r#"<path d="M3 4.5h18v2L14.3 14v5.4l-4.6 2V14L3 6.5z"/>"#,
    "enter" => r#"<path d="M21 5v7a2.5 2.5 0 0 1-2.5 2.5H3m5-5-5 5 5 5"/>"#,
    "pin" => r#"<path d="m13.2 2.5 8.3 8.3-3.8.8-4 4-.2 3.3-8.4-8.4 3.3-.2 4-4zM9.3 14.7 3 21"/>"#,
    "document" => r#"<path d="M6.8 2.5H14l5.5 5.6v11.1a2.3 2.3 0 0 1-2.3 2.3H6.8a2.3 2.3 0 0 1-2.3-2.3V4.8a2.3 2.3 0 0 1 2.3-2.3zM13.5 3v4a1.6 1.6 0 0 0 1.6 1.6H19M8.5 13h7m-7 4h5"/>"#,
    "stack" => r#"<path d="m12 2.6 9.5 5-9.5 5-9.5-5zM2.5 12l9.5 5 9.5-5m-19 4.5 9.5 5 9.5-5"/>"#,
    "sliders" => r#"<path d="M3 7h3m5 0h10M3 17h10m5 0h3"/><circle cx="8.5" cy="7" r="2.5"/><circle cx="15.5" cy="17" r="2.5"/>"#,
    "box" => r#"<path d="m12 2 9 5v10l-9 5-9-5V7zM3.4 7.2 12 12l8.6-4.8M12 12v9.5M7.5 4.5l9 5"/>"#,
    "warning" => r#"<path d="M10.2 4.6a2 2 0 0 1 3.6 0l8 13.7a1.8 1.8 0 0 1-1.6 2.7H3.8a1.8 1.8 0 0 1-1.6-2.7zM12 9v4.7M12 17.2v.1"/>"#,
    "external" => r#"<path d="M10 4H6a3 3 0 0 0-3 3v11a3 3 0 0 0 3 3h11a3 3 0 0 0 3-3v-4M14 3h7v7M21 3 10.5 13.5"/>"#,
}

impl AssetSource for Glyphs {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(source(path).map(Cow::Borrowed))
    }

    fn list(&self, prefix: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(NAMES
            .iter()
            .copied()
            .filter(|name| name.starts_with(prefix))
            .map(SharedString::from)
            .collect())
    }
}

pub fn icon(name: &'static str, width: f32, color: u32) -> Svg {
    let key = if source(name).is_some() {
        name
    } else {
        "command"
    };
    svg().path(key).size(px(width)).text_color(rgb(color))
}
