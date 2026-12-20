//! 录入只接收管理窗口自身的事件，最终注册与持久化由常驻端确认。
use super::*;
use gpui::MouseButton;
use gpui::{Modifiers, MouseDownEvent, NavigationDirection, ScrollWheelEvent};
use quicker_windows::trigger::{Gesture, Mouse, Trigger};

pub(super) struct Change {
    before: Option<Binding>,
    after: Option<Binding>,
}

fn validate(
    value: &Binding,
    original: Option<&Binding>,
    existing: &[Binding],
    scope: &str,
) -> Result<(), String> {
    if value.trigger.is_empty() {
        return Err("请先录入快捷键或选择鼠标按键".into());
    }
    let trigger = Trigger::parse(&value.trigger)?;
    if value.app.contains(['\\', '/', '\0']) {
        return Err("生效范围只填进程名，例如 notepad.exe".into());
    }
    if !scope.is_empty() && !scope.eq_ignore_ascii_case(&value.app) {
        return Err(format!("此动作仅在 {scope} 中可用，请调整生效范围"));
    }
    if original.is_some_and(|old| !existing.contains(old)) {
        return Err("原绑定已变更，请重新选择动作或点击新增绑定。".into());
    }
    if existing.iter().any(|b| {
        Some(b) != original
            && b.app.eq_ignore_ascii_case(&value.app)
            && Trigger::parse(&b.trigger) == Ok(trigger)
    }) {
        return Err("此生效范围已有相同触发方式，请更换组合或修改原绑定。".into());
    }
    Ok(())
}

impl Manager {
    pub(super) fn watch_bindings(&self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [&self.trigger, &self.param, &self.process] {
            cx.subscribe(input, |s, _, _: &Edited, cx| {
                s.remove = false;
                s.recording = false;
                s.notice = None;
                cx.notify()
            })
            .detach();
        }
        cx.on_blur(&self.focus, window, |s, _, cx| s.cancel_record(cx))
            .detach();
        cx.observe_window_activation(window, |s, w, cx| {
            if !w.is_window_active() {
                s.cancel_record(cx)
            }
        })
        .detach();
    }
    fn binding(&self, cx: &Context<Self>) -> Binding {
        Binding {
            target: self.key.clone(),
            trigger: self.trigger.read(cx).text().trim().into(),
            app: self.process.read(cx).text().trim().into(),
            param: self.param.read(cx).text(),
        }
    }
    fn check(&self, value: &Binding, data: &Snapshot) -> Result<(), String> {
        let scope = data.local.get(&value.target).map_or("", |a| a.app.as_str());
        validate(value, self.edit.as_ref(), &data.bindings, scope)
    }
    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        if self.pending.is_some() || self.recording || self.remove {
            return;
        }
        let Some(data) = &self.data else { return };
        if !data
            .entries
            .iter()
            .any(|e| e.key == self.key && e.available)
        {
            return;
        }
        let value = self.binding(cx);
        if let Err(message) = self.check(&value, data) {
            self.notice = Some((message, true));
            cx.notify();
            return;
        }
        self.pending = Some(Change {
            before: self.edit.clone(),
            after: Some(value.clone()),
        });
        self.notice = None;
        send(data.epoch, Action::Save(self.edit.clone(), value));
        cx.notify();
    }
    pub(super) fn remove_binding(&mut self, b: Binding, cx: &mut Context<Self>) {
        let Some(data) = &self.data else { return };
        if self.pending.is_some() {
            return;
        }
        let epoch = data.epoch;
        self.cancel_record(cx);
        self.pending = Some(Change {
            before: Some(b.clone()),
            after: None,
        });
        self.notice = None;
        send(epoch, Action::Remove(b));
        cx.notify()
    }
    pub(super) fn binding_saved(&mut self, cx: &mut Context<Self>) {
        let Some(change) = self.pending.take() else {
            return;
        };
        if self.draft.is_some() || self.edit != change.before {
            return;
        }
        // 回执到达前可能已切换动作，或继续修改。保持用户后来输入的内容。
        let expected = change.after.as_ref().or(change.before.as_ref()).unwrap();
        if self.key != expected.target {
            return;
        }
        if self.binding(cx) != *expected {
            self.edit = change.after;
            self.notice = Some(("上次操作已完成，当前输入尚未保存。".into(), false));
            return;
        }
        let removed = change.after.is_none();
        let next = change.after.or_else(|| {
            self.data
                .as_ref()?
                .bindings
                .iter()
                .find(|b| b.target == self.key)
                .cloned()
        });
        self.edit(next, cx);
        self.notice = Some((
            (if removed {
                "已移除绑定"
            } else {
                "已保存绑定"
            })
            .into(),
            false,
        ));
    }
    pub(super) fn cancel_record(&mut self, cx: &mut Context<Self>) {
        if self.recording {
            self.recording = false;
            self.notice = None;
            cx.notify()
        }
    }
    fn fill_trigger(&mut self, text: &str, cx: &mut Context<Self>) {
        set(&self.trigger, text, cx);
        self.remove = false;
        self.recording = false;
        self.notice = None;
        cx.notify();
    }
    pub(super) fn record(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.recording {
            return;
        }
        if !self.focus.is_focused(window) {
            self.cancel_record(cx);
            return;
        }
        let k = &ev.keystroke;
        if !ev.is_held {
            let m = k.modifiers;
            if k.key == "escape" && !m.control && !m.alt && !m.shift && !m.platform {
                self.cancel_record(cx);
            } else if let Some(t) = recorded_key(&k.key, m) {
                self.fill_trigger(&t, cx);
            } else {
                self.notice = Some(("请按带修饰键的组合，例如 Ctrl+Shift+K".into(), true));
                cx.notify();
            }
        }
        window.prevent_default();
        cx.stop_propagation()
    }
    pub(super) fn record_mouse(
        &mut self,
        ev: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.recording || !self.focus.is_focused(w) {
            return;
        }
        let name = match ev.button {
            MouseButton::Left => return,
            MouseButton::Right => "RButton",
            MouseButton::Middle => "Middle",
            MouseButton::Navigate(NavigationDirection::Back) => "X1",
            MouseButton::Navigate(NavigationDirection::Forward) => "X2",
        };
        self.mouse_key(name, ev.modifiers, w, cx)
    }
    fn mouse_key(&mut self, name: &str, mods: Modifiers, w: &mut Window, cx: &mut Context<Self>) {
        self.fill_trigger(
            &format!(
                "{}{name}",
                prefix(mods.control, mods.shift, mods.alt, mods.platform)
            ),
            cx,
        );
        w.prevent_default();
        cx.stop_propagation();
    }
    fn wheel(&mut self, ev: &ScrollWheelEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.recording || !self.focus.is_focused(w) {
            return;
        }
        // GPUI 在 Windows 上会把 Shift + 滚轮映射到水平轴。
        let delta = ev.delta.pixel_delta(px(12.));
        let dy = if ev.modifiers.shift && delta.y == px(0.) {
            delta.x
        } else {
            delta.y
        };
        if dy != px(0.) {
            self.mouse_key(
                if dy > px(0.) { "WheelUp" } else { "WheelDown" },
                ev.modifiers,
                w,
                cx,
            )
        }
    }
    fn option(
        &self,
        id: usize,
        title: &'static str,
        value: String,
        active: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        row()
            .id(("trigger-option", id))
            .h(px(26.))
            .flex_1()
            .justify_center()
            .rounded(px(6.))
            .text_size(px(12.))
            .cursor_pointer()
            .bg(rgb(if active { TINT } else { WASH }))
            .text_color(rgb(if active { ACCENT } else { SUB }))
            .hover(|s| s.bg(rgb(TINT)).text_color(rgb(ACCENT)))
            .on_click(cx.listener(move |s, _, _, cx| s.fill_trigger(&value, cx)))
            .child(title)
    }
    pub(super) fn trigger_editor(&self, cx: &mut Context<Self>) -> Div {
        let binding = self.binding(cx);
        let current = &binding.trigger;
        let issue = self
            .data
            .as_ref()
            .and_then(|d| self.check(&binding, d).err());
        let mut block = col()
            .mb(px(17.))
            .gap(px(7.))
            .on_scroll_wheel(cx.listener(Self::wheel))
            .child(
                row()
                    .gap(px(8.))
                    .child(div().min_w(px(0.)).flex_1().child(self.trigger.clone()))
                    .child(
                        row()
                            .id("record")
                            .h(px(38.))
                            .gap(px(5.))
                            .px(px(10.))
                            .border_1()
                            .border_color(rgb(if self.recording { ACCENT } else { LINE }))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .text_size(px(13.))
                            .text_color(rgb(ACCENT))
                            .when(self.recording, |s| s.bg(rgb(TINT)))
                            .hover(|s| s.bg(rgb(TINT)))
                            .child(icon("keyboard", 16., ACCENT))
                            .child(if self.recording { "取消" } else { "录入" })
                            .on_click(cx.listener(|s, _, w, cx| {
                                s.recording = !s.recording;
                                s.notice = None;
                                s.remove = false;
                                w.focus(&s.focus);
                                cx.notify()
                            })),
                    ),
            );
        if self.recording {
            return block.child(
                muted("按组合键或在这里按鼠标键、滚动滚轮。Esc 取消。已被占用的组合可手填。")
                    .text_color(rgb(ACCENT)),
            );
        }
        if let Some(message) = issue.filter(|_| !current.is_empty() && self.notice.is_none()) {
            block = block.child(muted(message).text_color(rgb(0xb34747)));
        } else {
            block = block.child(muted("录入快捷键，或点选鼠标按键设置手势。"));
        }
        let parsed = Trigger::parse(current).ok();
        let mut buttons = row().gap(px(4.));
        for (i, (title, name)) in [
            ("右键", "RButton"),
            ("中键", "Middle"),
            ("X1", "X1"),
            ("X2", "X2"),
            ("滚↑", "WheelUp"),
            ("滚↓", "WheelDown"),
        ]
        .into_iter()
        .enumerate()
        {
            let value = mouse_choice(current, name);
            let active = parsed.is_some() && Trigger::parse(&value).ok() == parsed;
            buttons = buttons.child(self.option(i, title, value, active, cx));
        }
        block = block.child(buttons);
        if let Some(Trigger::Mouse(mouse, _) | Trigger::Gesture(mouse, _, _)) = parsed
            && !matches!(mouse, Mouse::WheelUp | Mouse::WheelDown)
        {
            let raw = current.split_once(':').map_or("", |(_, code)| code.trim());
            let mut modes = row().gap(px(4.));
            for (i, (title, code)) in [("单击", ""), ("双击", "Double"), ("长按", "Hold")]
                .into_iter()
                .enumerate()
            {
                modes = modes.child(self.option(
                    i + 6,
                    title,
                    with_gesture(current, code),
                    raw.eq_ignore_ascii_case(code),
                    cx,
                ))
            }
            let mut arrows = row().gap(px(4.));
            for (i, (title, step)) in [
                ("↑", 'U'),
                ("↓", 'D'),
                ("←", 'L'),
                ("→", 'R'),
                ("撤回", ' '),
            ]
            .into_iter()
            .enumerate()
            {
                let value = extend(current, step);
                arrows = arrows.child(self.option(i + 9, title, value, false, cx))
            }
            let hint = if let Some(Trigger::Gesture(_, _, Gesture::Stroke(dirs))) = parsed {
                let line: String = dirs
                    .into_iter()
                    .filter_map(|b| match b {
                        b'U' => Some('↑'),
                        b'D' => Some('↓'),
                        b'L' => Some('←'),
                        b'R' => Some('→'),
                        _ => None,
                    })
                    .collect();
                format!("按住并移动  {line}  再松开")
            } else {
                "点方向可组合手势，最多 8 段。".into()
            };
            block = block.child(modes).child(arrows).child(muted(hint));
        }
        block
    }
}

// Ctrl+Right 是键盘方向键。鼠标单击必须写 RButton，只有手势可以简写成 Right。
fn with_gesture(value: &str, code: &str) -> String {
    let base = value.split(':').next().unwrap_or_default().trim();
    let mut result = base.to_owned();
    if code.is_empty() {
        if base
            .rsplit('+')
            .next()
            .is_some_and(|k| k.trim().eq_ignore_ascii_case("Right"))
        {
            result.truncate(base.rfind('+').map_or(0, |p| p + 1));
            result.push_str("RButton")
        }
    } else {
        result.push(':');
        result.push_str(code);
    }
    result
}
fn mouse_choice(current: &str, key: &str) -> String {
    let Ok(trigger) = Trigger::parse(current) else {
        return key.into();
    };
    let modifiers = current.rsplit_once('+').map_or("", |(s, _)| s);
    let base = if modifiers.is_empty() {
        key.into()
    } else {
        format!("{modifiers}+{key}")
    };
    if matches!(trigger, Trigger::Gesture(..)) && !key.starts_with("Wheel") {
        with_gesture(&base, current.split_once(':').unwrap().1.trim())
    } else {
        base
    }
}
fn extend(current: &str, step: char) -> String {
    let mut dirs = current
        .split_once(':')
        .map(|(_, code)| code.trim().to_ascii_uppercase())
        .filter(|code| matches!(Gesture::parse(code), Ok(Gesture::Stroke(_))))
        .unwrap_or_default();
    if step == ' ' {
        dirs.pop();
    } else {
        dirs.push(step);
        if Gesture::parse(&dirs).is_err() {
            return current.into();
        }
    }
    with_gesture(current, &dirs)
}

fn prefix(ctrl: bool, shift: bool, alt: bool, win: bool) -> String {
    let mut v = String::new();
    for (on, prefix) in [
        (ctrl, "Ctrl+"),
        (alt, "Alt+"),
        (shift, "Shift+"),
        (win, "Win+"),
    ] {
        if on {
            v.push_str(prefix)
        }
    }
    v
}
// GPUI 把 Shift + 数字、减号或等号转换成字符，并移除 Shift。
// 根据活动键盘布局还原可注册的虚拟键，不读取当前按键状态。
fn recorded_key(key: &str, m: Modifiers) -> Option<String> {
    if key.len() == 1 && !key.as_bytes()[0].is_ascii_alphabetic() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::VkKeyScanW;
        let scan = unsafe { VkKeyScanW(u16::from(key.as_bytes()[0])) };
        if let Some(unshifted) = shifted_symbol(scan) {
            return chord(&unshifted.to_string(), m.control, true, m.alt, m.platform);
        }
    }
    chord(key, m.control, m.shift, m.alt, m.platform)
}
fn shifted_symbol(scan: i16) -> Option<char> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_OEM_MINUS, VK_OEM_PLUS};
    if scan >> 8 != 1 {
        return None;
    }
    match (scan as u16) & 0xff {
        VK_OEM_MINUS => Some('-'),
        VK_OEM_PLUS => Some('='),
        key @ 0x30..=0x39 => Some(key as u8 as char),
        _ => None,
    }
}
fn chord(key: &str, ctrl: bool, shift: bool, alt: bool, win: bool) -> Option<String> {
    let mut v = prefix(ctrl, shift, alt, win);
    if v.is_empty() || !key.is_ascii() || key.is_empty() {
        return None;
    }
    v.push_str(&key[..1].to_ascii_uppercase());
    v.push_str(&key[1..]);
    quicker_windows::keys::parse(&v).ok().map(|_| v)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample(trigger: &str, app: &str) -> Binding {
        Binding {
            trigger: trigger.into(),
            app: app.into(),
            param: String::new(),
            target: "demo".into(),
        }
    }

    #[test]
    fn conflict_checks_use_registration_semantics_and_per_app_scope() {
        let original = sample("Ctrl+Alt+Delete", "editor.EXE");
        let existing = [original.clone(), sample("Right:dl", "")];
        let edit = sample("ALT + Ctrl + Del", "editor.exe");
        assert!(validate(&edit, None, &existing, "").is_err());
        assert!(validate(&edit, Some(&original), &existing, "EDITOR.EXE").is_ok());
        assert!(validate(&edit, Some(&original), &[], "").is_err());
        assert!(validate(&edit, None, &[], "paint.exe").is_err());
        assert!(validate(&sample("RButton:DL", ""), None, &existing, "").is_err());
        assert!(validate(&sample("RButton:DL", "editor.exe"), None, &existing, "").is_ok());
        assert!(validate(&sample("Ctrl+K", r"C:\demo.exe"), None, &[], "").is_err());
        assert!(validate(&sample("K", ""), None, &[], "").is_err());
    }
    #[test]
    fn mouse_presets_keep_modifiers_and_distinguish_right_arrow_from_button() {
        assert_eq!(mouse_choice("Ctrl+Alt+K", "X1"), "Ctrl+Alt+X1");
        assert_eq!(mouse_choice("Shift+Right:DL", "Middle"), "Shift+Middle:DL");
        assert_eq!(mouse_choice("Shift+Right:DL", "WheelUp"), "Shift+WheelUp");
        assert_eq!(with_gesture("Ctrl+Right:DL", ""), "Ctrl+RButton");
        assert_eq!(with_gesture("X2:Hold", "Double"), "X2:Double");
        assert!(matches!(
            Trigger::parse("Ctrl+Right"),
            Ok(Trigger::Keyboard(_))
        ));
        assert!(matches!(
            Trigger::parse("Ctrl+RButton"),
            Ok(Trigger::Mouse(Mouse::Right, _))
        ));
        for name in ["RButton", "Middle", "X1", "X2", "WheelUp", "WheelDown"] {
            let text = mouse_choice("Ctrl+Shift+Middle:Hold", name);
            assert!(Trigger::parse(&text).is_ok());
        }
    }
    #[test]
    fn gesture_editor_never_appends_duplicate_or_excess_segments() {
        let mut value = "Right:Hold".to_owned();
        for ch in "UDLRUDLR".chars() {
            value = extend(&value, ch);
            assert_eq!(extend(&value, ch), value);
            assert!(matches!(Trigger::parse(&value), Ok(Trigger::Gesture(..))));
        }
        assert_eq!(extend(&value, 'D'), value);
        assert_eq!(extend(&value, ' '), "Right:UDLRUDL");
        assert_eq!(extend("Right:L", ' '), "RButton");
    }
    #[test]
    fn shifted_symbols_map_to_original_windows_keys() {
        assert_eq!(shifted_symbol(0x131), Some('1'));
        assert_eq!(shifted_symbol(0x1bd), Some('-'));
        assert_eq!(shifted_symbol(0x1bb), Some('='));
        assert_eq!(shifted_symbol(-1), None);
        assert_eq!(shifted_symbol(0x631), None);
    }
    #[test]
    fn records_parseable_chords() {
        assert_eq!(
            chord("k", true, true, false, false).as_deref(),
            Some("Ctrl+Shift+K")
        );
        assert_eq!(
            chord("f22", true, false, true, false).as_deref(),
            Some("Ctrl+Alt+F22")
        );
        assert!(chord("x", false, false, false, false).is_none());
        assert!(chord("control", false, false, false, false).is_none());
        assert!(chord("字", true, false, false, false).is_none());
    }
}
