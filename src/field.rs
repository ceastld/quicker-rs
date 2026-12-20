//! 管理器的单行输入。内部所有位置都为 UTF-8 字节，只有 IME 接口使用 UTF-16。
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Div, ElementInputHandler,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, KeyBinding, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, ShapedLine, SharedString, TextRun,
    UTF16Selection, Window, actions, canvas, div, fill, point, prelude::*, px, rgb, size,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub struct Edited;
pub struct Field {
    focus: FocusHandle,
    placeholder: SharedString,
    value: String,
    secret: bool,
    password_error: Option<&'static str>,
    anchor: usize,
    cursor: usize,
    marked: Option<Range<usize>>,
    dragging: bool,
    scroll: Pixels,
    layout: Option<(Bounds<Pixels>, ShapedLine)>,
}

impl EventEmitter<Edited> for Field {}
impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

#[derive(Clone, Copy)]
enum Motion {
    Left,
    Right,
    Home,
    End,
    PrevWord,
    NextWord,
}
enum Edit {
    Move(Motion, bool),
    Erase(Motion),
    All,
    Copy,
    Cut,
    Paste,
    Tab(bool),
}
use Edit::*;
use Motion::*;

// 快捷键只在此组件获得焦点时生效，不拦截管理器其他区域的按键。
macro_rules! bindings {
    ($($key:literal => $action:ident: $edit:expr),+ $(,)?)=>{
        actions!(quicker_field,[$($action),+]);
        pub fn init(cx:&mut App){
            cx.bind_keys([$(KeyBinding::new($key,$action,Some("QuickerField"))),+]);
        }
        fn listeners(view:Div,cx:&mut Context<Field>)->Div{
            view$(.on_action(cx.listener(|this,_:&$action,window,cx|this.edit($edit,window,cx))))+
        }
    }
}
bindings! {
    "left"=>GoLeft:Move(Left,false), "right"=>GoRight:Move(Right,false),
    "shift-left"=>GrowLeft:Move(Left,true), "shift-right"=>GrowRight:Move(Right,true),
    "home"=>LineStart:Move(Home,false), "end"=>LineEnd:Move(End,false),
    "shift-home"=>GrowStart:Move(Home,true), "shift-end"=>GrowEnd:Move(End,true),
    "ctrl-left"=>WordLeft:Move(PrevWord,false), "ctrl-right"=>WordRight:Move(NextWord,false),
    "ctrl-shift-left"=>GrowWordLeft:Move(PrevWord,true), "ctrl-shift-right"=>GrowWordRight:Move(NextWord,true),
    "backspace"=>EraseLeft:Erase(Left), "delete"=>EraseRight:Erase(Right),
    "ctrl-backspace"=>ErasePrevWord:Erase(PrevWord), "ctrl-delete"=>EraseNextWord:Erase(NextWord),
    "ctrl-a"=>SelectEverything:All, "ctrl-c"=>CopySelection:Copy,
    "ctrl-v"=>PasteText:Paste, "ctrl-x"=>CutSelection:Cut,
    "tab"=>FocusNext:Tab(false), "shift-tab"=>FocusPrev:Tab(true),
}

// 只剔除粘贴时意外带入的首尾空白。不能截断、拼接多行或把无效输入视为沿用旧值。
fn password_input(text: &str, retained: usize, paste: bool) -> Result<&str, &'static str> {
    let value = if paste { text.trim() } else { text };
    if paste && value.is_empty() {
        return Err("未粘贴密钥，请复制有效文本后重试。");
    }
    if !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("密钥只接受可见 ASCII 字符，不能包含空格或换行。");
    }
    if value.len().saturating_add(retained) > 8192 {
        return Err("密钥不能超过 8192 个字符。");
    }
    Ok(value)
}

fn single_line(value: &str) -> String {
    value
        .replace("\r\n", " ")
        .replace(['\r', '\n', '\t', '\u{2028}', '\u{2029}'], " ")
        .replace('\0', "")
}

fn bytes(value: &str, range: Range<usize>) -> Range<usize> {
    let index = |units: usize| {
        let mut left = units;
        for (i, ch) in value.char_indices() {
            if left < ch.len_utf16() {
                return i;
            }
            left -= ch.len_utf16();
        }
        value.len()
    };
    let start = index(range.start);
    start..index(range.end).max(start)
}

fn units(value: &str, range: Range<usize>) -> Range<usize> {
    let start = value[..range.start].encode_utf16().count();
    start..start + value[range].encode_utf16().count()
}

fn destination(text: &str, at: usize, motion: Motion) -> usize {
    match motion {
        Home => 0,
        End => text.len(),
        Left => text[..at]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i),
        Right => at + text[at..].graphemes(true).next().map_or(0, str::len),
        PrevWord => text[..at]
            .unicode_word_indices()
            .next_back()
            .map_or(0, |(i, _)| i),
        NextWord => text[at..]
            .unicode_word_indices()
            .find(|(i, _)| *i > 0)
            .map_or(text.len(), |(i, _)| at + i),
    }
}

impl Field {
    pub fn password(placeholder: &str, cx: &mut Context<Self>) -> Self {
        Self {
            secret: true,
            ..Self::new(placeholder, cx)
        }
    }
    pub fn new(placeholder: &str, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            placeholder: placeholder.to_owned().into(),
            value: String::new(),
            secret: false,
            password_error: None,
            anchor: 0,
            cursor: 0,
            marked: None,
            dragging: false,
            scroll: px(0.),
            layout: None,
        }
    }
    pub fn text(&self) -> String {
        self.value.clone()
    }

    pub fn password_value(&self) -> Result<&str, &'static str> {
        debug_assert!(self.secret);
        if let Some(reason) = self.password_error {
            return Err(reason);
        }
        Ok(&self.value)
    }

    fn reject_password(&mut self, reason: &'static str, cx: &mut Context<Self>) {
        self.password_error = Some(reason);
        cx.emit(Edited);
        cx.notify();
    }

    /// 由外部切换记录时设置，避免向订阅者回送一次用户编辑事件。
    pub fn set(&mut self, value: &str, cx: &mut Context<Self>) {
        self.password_error = None;
        self.value = single_line(value);
        self.cursor = self.value.len();
        self.anchor = self.cursor;
        self.dragging = false;
        self.marked = None;
        self.scroll = px(0.);
        self.layout = None;
        cx.notify()
    }
    fn selection(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }
    fn replace(
        &mut self,
        range: Range<usize>,
        value: &str,
        ime: bool,
        selection: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if self.secret
            && let Err(message) = password_input(value, self.value.len() - range.len(), false)
        {
            self.reject_password(message, cx);
            return;
        }
        let s = if self.secret {
            std::borrow::Cow::Borrowed(value)
        } else {
            std::borrow::Cow::Owned(single_line(value))
        };
        let changed = self.password_error.take().is_some() || self.value[range.clone()] != *s;
        let start = range.start;
        let end = start + s.len();
        self.value.replace_range(range, &s);
        self.marked = (ime && end > start).then_some(start..end);
        // 输入法给出的选区相对新组合串，而不是相对旧的全文或旧选区。
        let selected = selection.map(|r| bytes(&s, r)).unwrap_or(s.len()..s.len());
        self.anchor = start + selected.start;
        self.cursor = start + selected.end;
        if changed {
            self.layout = None;
            cx.emit(Edited);
        }
        cx.notify();
    }
    fn edit(&mut self, cmd: Edit, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            cx.propagate();
            return;
        }
        let selected = self.selection();
        match cmd {
            Move(motion, extend) => {
                self.cursor = match (extend, motion, selected.is_empty()) {
                    (false, Left, false) => selected.start,
                    (false, Right, false) => selected.end,
                    _ => destination(&self.value, self.cursor, motion),
                };
                if !extend {
                    self.anchor = self.cursor
                }
            }
            Erase(motion) => {
                if selected.is_empty() {
                    self.anchor = destination(&self.value, self.cursor, motion)
                }
                return self.replace(self.selection(), "", false, None, cx);
            }
            All => {
                self.anchor = 0;
                self.cursor = self.value.len()
            }
            Copy | Cut if !self.secret && !selected.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    self.value[selected.clone()].into(),
                ));
                if matches!(cmd, Cut) {
                    return self.replace(selected, "", false, None, cx);
                }
            }
            Paste => {
                let text = cx.read_from_clipboard().and_then(|item| item.text());
                if self.secret {
                    let input = password_input(
                        text.as_deref().unwrap_or_default(),
                        self.value.len() - selected.len(),
                        true,
                    );
                    return match input {
                        Ok(value) => self.replace(selected, value, false, None, cx),
                        Err(message) => self.reject_password(message, cx),
                    };
                }
                if let Some(text) = text {
                    return self.replace(selected, &text, false, None, cx);
                }
            }
            Tab(back) => {
                if back {
                    window.focus_prev()
                } else {
                    window.focus_next()
                }
            }
            _ => return,
        }
        cx.notify();
    }
    fn hit(&self, x: Pixels) -> usize {
        let Some((bounds, line)) = &self.layout else {
            return self.cursor;
        };
        if self.value.is_empty() {
            return 0;
        }
        let index = line
            .closest_index_for_x(x - bounds.left() + self.scroll)
            .min(self.value.len());
        self.value.floor_char_boundary(index)
    }
    fn mouse(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        self.dragging = true;
        let index = self.hit(event.position.x);
        if event.click_count >= 3 {
            self.anchor = 0;
            self.cursor = self.value.len();
        } else if event.click_count == 2 && !self.value.is_empty() {
            let at = index.min(self.value.len() - 1);
            if let Some((offset, word)) = self
                .value
                .split_word_bound_indices()
                .find(|(i, w)| at < *i + w.len())
            {
                self.anchor = offset;
                self.cursor = offset + word.len();
            }
        } else {
            self.cursor = index;
            if !event.modifiers.shift {
                self.anchor = index;
            }
        }
        cx.notify();
    }
    fn drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.dragging && event.pressed_button == Some(MouseButton::Left) {
            self.cursor = self.hit(event.position.x);
            cx.notify();
        }
    }
    fn ime_target(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|r| bytes(&self.value, r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection())
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = bytes(&self.value, r);
        *actual = Some(units(&self.value, range.clone()));
        if self.secret {
            return Some("*".repeat(range.len()));
        }
        Some(self.value[range].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: units(&self.value, self.selection()),
            reversed: self.cursor < self.anchor,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone().map(|r| units(&self.value, r))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(self.ime_target(r), text, false, None, cx)
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(self.ime_target(r), text, true, sel, cx)
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let Some((_, line)) = &self.layout else {
            return Some(bounds);
        };
        let range = bytes(&self.value, r);
        let x = |i| {
            (bounds.left() + line.x_for_index(i) - self.scroll)
                .max(bounds.left())
                .min(bounds.right())
        };
        let start = x(range.start);
        Some(Bounds::new(
            point(start, bounds.top()),
            size((x(range.end) - start).max(px(1.)), bounds.size.height),
        ))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (bounds, _) = self.layout.as_ref()?;
        bounds
            .contains(&p)
            .then(|| self.value[..self.hit(p.x)].encode_utf16().count())
    }
}

fn visible_offset(old: Pixels, caret: Pixels, width: Pixels, viewport: Pixels) -> Pixels {
    let room = (viewport - px(2.)).max(px(0.));
    old.min(caret)
        .max(caret - room)
        .min((width - room).max(px(0.)))
}

impl Field {
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let focused = self.focus.is_focused(window);
        let (label, color) = if self.value.is_empty() {
            (self.placeholder.clone(), 0x8795a5)
        } else if self.secret {
            (SharedString::from("*".repeat(self.value.len())), 0x203143)
        } else {
            (SharedString::from(self.value.clone()), 0x203143)
        };
        let run = TextRun {
            len: label.len(),
            font: window.text_style().font(),
            color: rgb(color).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(label, px(14.), &[run], None);
        let caret = line.x_for_index(self.cursor);
        self.scroll = if focused {
            visible_offset(self.scroll, caret, line.width, bounds.size.width)
        } else {
            px(0.)
        };
        let left = bounds.left() - self.scroll;
        let horizontal = |i| left + line.x_for_index(i);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let selection = self.selection();
            if focused && !selection.is_empty() {
                window.paint_quad(fill(
                    Bounds::from_corners(
                        point(horizontal(selection.start), bounds.top()),
                        point(horizontal(selection.end), bounds.bottom()),
                    ),
                    rgb(0xccefe9),
                ));
            }
            let _ = line.paint(point(left, bounds.top()), px(20.), window, cx);
            if focused {
                if let Some(mark) = &self.marked {
                    window.paint_quad(fill(
                        Bounds::from_corners(
                            point(horizontal(mark.start), bounds.bottom() - px(1.)),
                            point(horizontal(mark.end), bounds.bottom()),
                        ),
                        rgb(0x098575),
                    ));
                }
                if selection.is_empty() {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(left + caret, bounds.top() + px(1.)),
                            size(px(1.5), px(18.)),
                        ),
                        rgb(0x098575),
                    ));
                }
            }
        });
        self.layout = Some((bounds, line));
    }
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let focus = self.focus.clone();
        let surface = canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                entity.update(cx, |field, cx| field.paint(bounds, window, cx));
            },
        )
        .w_full()
        .h(px(20.));
        listeners(div(), cx)
            .key_context("QuickerField")
            .track_focus(&self.focus)
            .tab_stop(true)
            .flex()
            .flex_grow()
            .w_full()
            .min_w(px(0.))
            .h(px(38.))
            .min_h(px(38.))
            .max_h(px(38.))
            .items_center()
            .px(px(11.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(0xdce3ea))
            .bg(rgb(0xffffff))
            .focus(|s| s.border_color(rgb(0x098575)))
            .text_size(px(14.))
            .line_height(px(20.))
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse))
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|f, _, _, _| f.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|f, _, _, _| f.dragging = false),
            )
            .child(surface)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn password_paste_trims_only_boundary_whitespace_and_reports_invalid_data() {
        assert_eq!(
            password_input("  token-123\r\n", 0, true).unwrap(),
            "token-123"
        );
        for s in ["", " \n", "ab cd", "ab\ncd", "ab\0cd", "密钥"] {
            assert!(password_input(s, 0, true).is_err());
        }
        assert!(password_input("x", 8191, true).is_ok());
        assert!(password_input("xy", 8191, true).is_err());
        assert!(password_input("", 0, false).is_ok());
        assert!(password_input(" ", 0, false).is_err());
    }
    #[test]
    fn composition_and_selection_use_utf16() {
        let text = "甲🧪中A";
        assert_eq!(&text[bytes(text, 1..3)], "🧪");
        assert_eq!(units(text, bytes(text, 3..20)), 3..5);
        assert_eq!(bytes(text, 2..2), 3..3);
        assert_eq!(single_line("甲\r\n乙\t丙\n丁"), "甲 乙 丙 丁");
    }
    #[test]
    fn movement_preserves_combining_characters() {
        let sample = "甲👩‍💻e\u{301}";
        let i = destination(sample, sample.len(), Left);
        assert_eq!(&sample[i..], "e\u{301}");
        assert_eq!(destination(sample, i, Left), "甲".len());
        assert_eq!(destination(sample, "甲".len(), Right), i);
    }
    #[test]
    fn scroll_keeps_caret_visible() {
        let end = visible_offset(px(0.), px(200.), px(200.), px(80.));
        assert_eq!(end, px(122.));
        assert_eq!(visible_offset(end, px(0.), px(200.), px(80.)), px(0.));
        assert_eq!(visible_offset(end, px(80.), px(80.), px(180.)), px(0.));
    }
}
