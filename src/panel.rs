use crate::{
    Event, Slot,
    config::{Action, Config},
    icons::{action_icon, icon},
    next::Library,
    shell::send,
};
use gpui::{
    Context, FocusHandle, FontWeight, KeyDownEvent, MouseButton, ScrollWheelEvent, Window, div,
    prelude::*, px, rgb,
};
use std::sync::Arc;

const SHORTCUTS: [&str; 12] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "="];
const PAGE: usize = SHORTCUTS.len();
const INK: u32 = 0x172F35;
const MUTED: u32 = 0x52656F;
const ACCENT: u32 = 0x00796F;
const SURFACE: u32 = 0xFFFFFF;
const LINE: u32 = 0xDAE4E6;
const HOVER: u32 = 0xE5F6F1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Scene,
    All,
    Local,
}

struct Card<'a> {
    name: &'a str,
    action: Option<&'a Action>,
    flow: Option<&'a str>,
    edit: Slot,
    bound: bool,
    hint: String,
}

impl Card<'_> {
    fn run(&self) -> Event {
        if let Some(id) = self.flow {
            return Event::Flow(id.into());
        }
        match self.action {
            Some(action) => Event::Run(
                action.clone(),
                matches!(self.edit, Slot::Next(_)) && !self.bound,
            ),
            None => Event::Edit(self.edit.clone()),
        }
    }
}

pub struct Panel {
    focus: FocusHandle,
    config: Config,
    app: String,
    error: Option<String>,
    query: String,
    indices: Vec<usize>,
    selected: usize,
    library: Option<Arc<Library>>,
    source: Source,
    pub notice: Option<String>,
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
            library: None,
            source: Source::Local,
            notice: None,
        }
    }

    pub fn show_local(&mut self) {
        self.source = Source::Local;
    }

    pub fn set_source(&mut self, library: Option<Arc<Library>>, reset: bool) {
        if reset || self.library.is_none() {
            self.source = if library.is_some() {
                Source::Scene
            } else {
                Source::Local
            };
        }
        self.library = library;
    }

    fn choose(&mut self, source: Source, cx: &mut Context<Self>) {
        self.source = source;
        self.query.clear();
        self.filter();
        cx.notify();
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
        self.notice = None;
        if let Some(library) = &self.library
            && self.source != Source::Local
        {
            let mut current = library.current(&self.app);
            if self.source == Source::All || current.is_empty() {
                current = (0..library.actions.len()).collect();
            }
            let query = self.query.to_lowercase();
            current.retain(|&i| {
                let a = &library.actions[i];
                query.is_empty()
                    || a.name.to_lowercase().contains(&query)
                    || a.context.to_lowercase().contains(&query)
                    || a.operation.to_lowercase().contains(&query)
                    || self
                        .config
                        .bindings
                        .get(&a.key)
                        .or(a.action.as_ref())
                        .is_some_and(|a| a.matches(&query))
            });
            self.indices = current;
        } else {
            self.indices = self.config.indices(&self.app, &self.query);
        }
    }

    fn card(&self, index: usize) -> Card<'_> {
        if let Some(library) = &self.library
            && self.source != Source::Local
        {
            let remote = &library.actions[index];
            let bound = self.config.bindings.get(&remote.key);
            let action = bound.or(remote.action.as_ref());
            let flow = remote.flow.as_deref().filter(|_| bound.is_none());
            let hint = if bound.is_some() {
                "本地绑定".to_owned()
            } else if action.is_none() && flow.is_none() {
                format!("待绑定 · {}", remote.operation)
            } else {
                remote.operation.clone()
            };
            return Card {
                name: bound.map_or(&remote.name, |a| &a.name),
                edit: Slot::Next(remote.key.clone()),
                action,
                flow,
                bound: bound.is_some(),
                hint: if remote.context.is_empty() {
                    hint
                } else {
                    format!("{hint} · {}", remote.context)
                },
            };
        }
        let a = &self.config.actions[index];
        Card {
            name: &a.name,
            action: Some(a),
            flow: None,
            edit: Slot::Local(Some(index)),
            bound: false,
            hint: String::new(),
        }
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
            send(self.card(index).run());
        }
    }

    fn key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;
        if mods.control || mods.platform || mods.alt {
            if mods.control && !ev.is_held {
                match key {
                    "n" => send(Event::Edit(Slot::Local(None))),
                    "r" => send(Event::Sync),
                    "l" => send(Event::Account),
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
                    send(Event::Edit(self.card(index).edit));
                }
            }
            "enter" if !ev.is_held => self.launch(self.selected),
            "f6" if self.library.is_some() => self.choose(
                match self.source {
                    Source::Scene => Source::All,
                    Source::All => Source::Local,
                    Source::Local => Source::Scene,
                },
                cx,
            ),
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

    fn tile(&self, slot: usize, index: usize) -> impl IntoElement {
        let selected = slot == self.selected;
        let card = self.card(index);
        let edit = card.edit.clone();
        let run = card.action.cloned();
        let confirm = matches!(edit, Slot::Next(_)) && !card.bound;
        let binding = edit.clone();
        let flow = card.flow.map(str::to_owned);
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
            .on_click(move |_, _, _| {
                if let Some(id) = &flow {
                    send(Event::Flow(id.clone()));
                    return;
                }
                send(match &run {
                    Some(action) => Event::Run(action.clone(), confirm),
                    None => Event::Edit(binding.clone()),
                })
            })
            .on_mouse_up(MouseButton::Right, move |_, _, _| {
                send(Event::Edit(edit.clone()))
            })
            .when(card.bound, |s| {
                s.child(
                    div()
                        .absolute()
                        .top(px(4.))
                        .left(px(6.))
                        .text_size(px(10.))
                        .text_color(rgb(ACCENT))
                        .child("本机"),
                )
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
            .when_some(card.action.filter(|_| card.flow.is_none()), |s, a| {
                s.child(action_icon(a))
            })
            .when(card.flow.is_some(), |s| {
                s.child(icon("activity", ACCENT, 26.))
            })
            .when(card.action.is_none() && card.flow.is_none(), |s| {
                s.child(
                    div()
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .text_size(px(12.))
                        .text_color(rgb(0x955000))
                        .child("待绑定"),
                )
            })
            .child(
                div()
                    .max_w(px(86.))
                    .truncate()
                    .text_size(px(14.))
                    .child(card.name.to_owned()),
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
                line = line.child(self.tile(page * PAGE + 4 * row + column, index));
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
                    .id("account")
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(30.))
                    .px(px(5.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(LINE)))
                    .on_click(|_, _, _| send(Event::Account))
                    .child(icon("user", ACCENT, 17.))
                    .child(if self.library.is_some() {
                        "账号"
                    } else {
                        "登录"
                    }),
            )
            .when(self.library.is_some(), |s| {
                s.child(
                    div()
                        .id("sync")
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(30.))
                        .w(px(26.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(LINE)))
                        .on_click(|_, _, _| send(Event::Sync))
                        .child(icon("sync", ACCENT, 18.)),
                )
            })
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
                    .on_click(|_, _, _| send(Event::Edit(Slot::Local(None))))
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
                        if self.library.is_some() {
                            "键入字母搜索"
                        } else {
                            "直接键入拼音或英文搜索"
                        }
                        .to_owned()
                    } else {
                        self.query.clone()
                    }),
            )
            .when(self.library.is_some(), |mut s| {
                for (mode, label) in [
                    (Source::Scene, "场景"),
                    (Source::All, "全部"),
                    (Source::Local, "本地"),
                ] {
                    s = s.child(
                        div()
                            .id(label)
                            .h(px(25.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .when(self.source == mode, |s| {
                                s.bg(rgb(HOVER)).text_color(rgb(ACCENT))
                            })
                            .hover(|s| s.bg(rgb(LINE)))
                            .on_click(cx.listener(move |this, _, _, cx| this.choose(mode, cx)))
                            .child(label),
                    );
                }
                s
            })
            .when(self.library.is_none(), |s| {
                s.child(div().text_size(px(12.)).text_color(rgb(MUTED)).child(
                    if self.query.is_empty() {
                        self.config.hotkey.clone()
                    } else {
                        "Esc  清空".into()
                    },
                ))
            });
        let hint = self
            .error
            .clone()
            .or_else(|| self.notice.clone())
            .unwrap_or_else(|| {
                if self.source != Source::Local
                    && let Some(&i) = self.indices.get(self.selected)
                {
                    let card = self.card(i);
                    return format!("{} · {}", card.name, card.hint);
                }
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
                    .truncate()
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
