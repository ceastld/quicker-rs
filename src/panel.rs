use crate::{
    Event,
    config::{Action, Config},
    icons::{action_icon, icon},
    shell::send,
};
use gpui::{
    Context, FocusHandle, FontWeight, KeyDownEvent, MouseButton, ScrollWheelEvent, Window, div,
    prelude::*, px, rgb,
};

const SHORTCUTS: [&str; 12] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "="];
const PAGE: usize = SHORTCUTS.len();
const INK: u32 = 0x172F35;
const MUTED: u32 = 0x52656F;
const ACCENT: u32 = 0x00796F;
const SURFACE: u32 = 0xFFFFFF;
const LINE: u32 = 0xDAE4E6;
const HOVER: u32 = 0xE5F6F1;

pub struct Panel {
    focus: FocusHandle,
    config: Config,
    app: String,
    error: Option<String>,
    query: String,
    indices: Vec<usize>,
    selected: usize,
}

impl Panel {
    pub fn new(config: Config, cx: &Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            config,
            app: String::new(),
            error: None,
            query: String::new(),
            indices: vec![],
            selected: 0,
        }
    }

    pub fn reset(
        &mut self,
        config: Config,
        app: String,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config = config;
        self.app = app;
        self.error = error;
        self.query.clear();
        self.filter();
        window.focus(&self.focus);
        cx.notify();
    }

    fn filter(&mut self) {
        self.selected = 0;
        self.indices = self.config.indices(&self.app, &self.query);
    }

    fn pages(&self) -> usize {
        self.indices.len().div_ceil(PAGE).max(1)
    }

    fn turn(&mut self, step: isize, cx: &mut Context<Self>) {
        let page = (self.selected / PAGE) as isize;
        self.selected = (page + step).rem_euclid(self.pages() as isize) as usize * PAGE;
        cx.notify();
    }

    fn launch(&self, slot: usize) {
        if let Some(&index) = self.indices.get(slot) {
            send(Event::Run(self.config.actions[index].clone()));
        }
    }

    fn key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;
        if mods.control || mods.platform || mods.alt {
            if mods.control && !ev.is_held {
                match key {
                    "n" => send(Event::Edit(None)),
                    "," => send(Event::Config),
                    "q" => send(Event::Quit),
                    _ => return,
                }
            }
            return;
        }
        match key {
            "escape" if !self.query.is_empty() => {
                self.query.clear();
                self.filter();
            }
            "escape" => send(Event::Hide),
            "backspace" => {
                self.query.pop();
                self.filter();
            }
            "f2" if !ev.is_held => {
                if let Some(&index) = self.indices.get(self.selected) {
                    send(Event::Edit(Some(index)));
                }
            }
            "enter" if !ev.is_held => self.launch(self.selected),
            "pageup" => self.turn(-1, cx),
            "pagedown" => self.turn(1, cx),
            "tab" => self.turn(if mods.shift { -1 } else { 1 }, cx),
            "left" | "right" | "up" | "down" => {
                let step = match key {
                    "left" => -1,
                    "right" => 1,
                    "up" => -4,
                    _ => 4,
                };
                self.selected = self
                    .selected
                    .saturating_add_signed(step)
                    .min(self.indices.len().saturating_sub(1));
            }
            _ if !ev.is_held && SHORTCUTS.contains(&key) => {
                if let Some(slot) = SHORTCUTS.iter().position(|s| *s == key) {
                    self.launch(self.selected / PAGE * PAGE + slot);
                }
            }
            _ if key.chars().count() == 1
                && self.query.len() < 64
                && key.chars().all(char::is_alphabetic) =>
            {
                self.query.push_str(key);
                self.filter();
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn tile(&self, slot: usize, index: usize, action: &Action) -> impl IntoElement {
        let selected = slot == self.selected;
        let run = action.clone();
        div()
            .id(("action", index))
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .w(px(95.))
            .h(px(82.))
            .rounded(px(10.))
            .border_1()
            .bg(rgb(if selected { 0xECFAF6 } else { SURFACE }))
            .border_color(rgb(if selected { ACCENT } else { LINE }))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)).border_color(rgb(ACCENT)))
            .active(|s| s.bg(rgb(0xC7EDE4)))
            .on_click(move |_, _, _| send(Event::Run(run.clone())))
            .on_mouse_up(MouseButton::Right, move |_, _, _| {
                send(Event::Edit(Some(index)))
            })
            .child(
                div()
                    .absolute()
                    .top(px(4.))
                    .right(px(8.))
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(SHORTCUTS[slot % PAGE]),
            )
            .child(action_icon(action))
            .child(
                div()
                    .max_w(px(86.))
                    .truncate()
                    .text_size(px(14.))
                    .child(action.name.clone()),
            )
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.selected / PAGE;
        let pages = self.pages();
        let mut grid = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .flex_shrink_0()
            .h(px(262.))
            .mt(px(12.));
        for (row, indices) in self
            .indices
            .chunks(PAGE)
            .nth(page)
            .unwrap_or(&[])
            .chunks(4)
            .enumerate()
        {
            let mut line = div().flex().gap(px(8.));
            for (column, &index) in indices.iter().enumerate() {
                line = line.child(self.tile(
                    page * PAGE + 4 * row + column,
                    index,
                    &self.config.actions[index],
                ));
            }
            grid = grid.child(line);
        }
        if self.indices.is_empty() {
            grid = grid
                .items_center()
                .justify_center()
                .text_color(rgb(MUTED))
                .child(if self.query.is_empty() {
                    "点击「添加」创建动作"
                } else {
                    "没有匹配的动作，按 Esc 清空搜索"
                });
        }
        let header = div()
            .flex()
            .h(px(54.))
            .items_center()
            .gap(px(5.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(30.))
                    .rounded(px(9.))
                    .bg(rgb(ACCENT))
                    .child(icon("mark", SURFACE, 24.)),
            )
            .child(
                div()
                    .ml(px(4.))
                    .flex_1()
                    .font_family("Segoe UI")
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(18.))
                    .child("Quicker RS"),
            )
            .child(
                div()
                    .id("add")
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .h(px(30.))
                    .px(px(9.))
                    .rounded(px(7.))
                    .bg(rgb(0xDDF3ED))
                    .text_color(rgb(0x00645D))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0xC4E9DD)))
                    .on_click(|_, _, _| send(Event::Edit(None)))
                    .child(icon("add", ACCENT, 16.))
                    .child("添加"),
            )
            .child(
                div()
                    .id("config")
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .h(px(30.))
                    .px(px(7.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(LINE)))
                    .on_click(|_, _, _| send(Event::Config))
                    .child(icon("config", MUTED, 16.))
                    .child("配置"),
            )
            .child(
                div()
                    .id("hide")
                    .size(px(30.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0xFCE7E7)))
                    .on_click(|_, _, _| send(Event::Hide))
                    .child(icon("close", MUTED, 18.)),
            );
        let search = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(11.))
            .h(px(36.))
            .bg(rgb(SURFACE))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(if self.query.is_empty() { LINE } else { ACCENT }))
            .child(icon("find", MUTED, 17.))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .when(self.query.is_empty(), |s| s.text_color(rgb(MUTED)))
                    .child(if self.query.is_empty() {
                        "直接键入拼音或英文搜索".to_owned()
                    } else {
                        self.query.clone()
                    }),
            )
            .child(div().text_size(px(12.)).text_color(rgb(MUTED)).child(
                if self.query.is_empty() {
                    self.config.hotkey.clone()
                } else {
                    "Esc  清空".into()
                },
            ));
        let hint = self.error.clone().unwrap_or_else(|| {
            if self.query.is_empty() {
                "数字键执行    ·    右键编辑    ·    滚轮翻页".into()
            } else {
                format!(
                    "{} 个匹配    ·    方向键选择    ·    回车执行",
                    self.indices.len()
                )
            }
        });
        let footer = div()
            .flex()
            .items_center()
            .h(px(54.))
            .gap(px(6.))
            .text_size(px(12.))
            .text_color(rgb(MUTED))
            .child(
                div()
                    .flex_1()
                    .when(self.error.is_some(), |s| s.text_color(rgb(0xAB301E)))
                    .child(hint),
            )
            .when(pages > 1, |s| {
                s.child(
                    div()
                        .id("prev")
                        .size(px(28.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(LINE)))
                        .on_click(cx.listener(|this, _, _, cx| this.turn(-1, cx)))
                        .child(icon("left", MUTED, 16.)),
                )
                .child(format!("{} / {pages}", page + 1))
                .child(
                    div()
                        .id("next")
                        .size(px(28.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(LINE)))
                        .on_click(cx.listener(|this, _, _, cx| this.turn(1, cx)))
                        .child(icon("right", MUTED, 16.)),
                )
            });
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .px(px(15.))
            .bg(rgb(0xF5F8F9))
            .border_1()
            .border_color(rgb(0xAFBFC3))
            .text_color(rgb(INK))
            .font_family("Microsoft YaHei UI")
            .text_size(px(13.))
            .on_key_down(cx.listener(Self::key_down))
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
                let y = ev.delta.pixel_delta(px(20.)).y;
                if y != px(0.) {
                    this.turn(if y < px(0.) { 1 } else { -1 }, cx);
                }
            }))
            .child(header)
            .child(search)
            .child(grid)
            .child(footer)
    }
}
