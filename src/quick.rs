//! 常驻执行器的动作快照。视图只发送键和版本号，不在界面线程执行动作。
use crate::{
    field::{Edited, Field},
    glyphs::icon,
    send,
};
use gpui::{
    Context, Entity, EntityInputHandler, Focusable, FontWeight, KeyDownEvent, ScrollWheelEvent,
    Window, div, prelude::*, px, rgb,
};
use quicker_windows::bridge::{Action, Entry, Section, Snapshot};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const KEYS: [&str; 12] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "="];
const PAGE: usize = KEYS.len();
const INK: u32 = 0x172b39;
const SUBTLE: u32 = 0x627483;
const ACCENT: u32 = 0x087f70;
const LINE: u32 = 0xe0e6eb;
const TINT: u32 = 0xebf8f5;
const WHITE: u32 = 0xffffff;

pub(crate) fn phonetic(s: &str) -> String {
    use pinyin::ToPinyin;
    let (mut full, mut initials) = (String::new(), String::new());
    for ch in s.chars() {
        if let Some(p) = ch.to_pinyin() {
            full.push_str(p.plain());
            if let Some(c) = p.plain().chars().next() {
                initials.push(c);
            }
        } else if ch.is_ascii_alphanumeric() {
            full.push(ch.to_ascii_lowercase());
            initials.push(ch.to_ascii_lowercase());
        }
    }
    format!("{full} {initials}")
}
struct Search {
    title: String,
    detail: String,
    pages: Vec<String>,
}
impl Search {
    fn from_entry(entry: &Entry) -> Self {
        Self {
            title: entry.title.to_lowercase(),
            detail: format!("{} {} {}", entry.detail, entry.key, phonetic(&entry.title))
                .to_lowercase(),
            pages: vec![],
        }
    }
    fn rank(&self, query: &str) -> Option<usize> {
        if self.title == query {
            return Some(0);
        }
        if self.detail.split_whitespace().any(|term| term == query) {
            return Some(1);
        }
        if self.title.starts_with(query) {
            return Some(2);
        }
        let matches = |term: &str| self.title.contains(term) || self.detail.contains(term);
        if query.split_whitespace().all(matches) {
            return Some(3);
        }
        self.pages
            .iter()
            .any(|page| {
                query
                    .split_whitespace()
                    .all(|term| matches(term) || page.contains(term))
            })
            .then_some(3)
    }
}
fn matching(index: &[Search], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (0..index.len()).collect();
    }
    let mut groups: [Vec<usize>; 4] = Default::default();
    for (i, item) in index.iter().enumerate() {
        if let Some(rank) = item.rank(&query) {
            groups[rank].push(i)
        }
    }
    groups.into_iter().flatten().collect()
}
fn turn(index: usize, count: usize, direction: isize) -> usize {
    let pages = count.div_ceil(PAGE).max(1);
    if pages == 1 {
        return index.min(count.saturating_sub(1));
    }
    let page = (index / PAGE) as isize;
    (page + direction).rem_euclid(pages as isize) as usize * PAGE
}
fn shortcut(key: &str, empty: bool, page: usize) -> Option<usize> {
    if !empty {
        return None;
    }
    KEYS.iter().position(|&s| s == key).map(|i| page * PAGE + i)
}

// 图标使用名称表达语义。来自账号的自定义动作没有固定名字时按动作类型回落。
pub(crate) fn badge(entry: &Entry) -> (&'static str, u32, u32) {
    let green = (0x087f70, 0xe1f5ef);
    let blue = (0x366acb, 0xe9f0fe);
    let purple = (0x7957c6, 0xefeafd);
    let orange = (0xb7681d, 0xfff0dc);
    let red = (0xc95865, 0xfce8ed);
    let (glyph, (fg, bg)) = match entry.title.trim() {
        _ if entry.key == "builtin:ready" => ("clock", orange),
        _ if entry.kind == "panel" => ("grid", green),
        "复制" => ("copy", green),
        "粘贴" => ("paste", blue),
        "剪切" => ("cut", red),
        "撤销" => ("undo", purple),
        "重做" => ("redo", purple),
        "截图" | "屏幕截图" => ("camera", purple),
        "剪贴板" => ("clipboard", orange),
        "显示桌面" => ("monitor", blue),
        "任务管理器" => ("activity", green),
        "文件管理" | "文件管理器" | "资源管理器" => ("folder", orange),
        "记事本" => ("note", green),
        "计算器" => ("calculator", purple),
        "系统设置" => ("settings", blue),
        "全选" => ("check", green),
        "保存" => ("save", blue),
        "查找" => ("search", orange),
        "新建标签" => ("plus", blue),
        "恢复标签" => ("clock", purple),
        "上个标签" => ("chevron-left", green),
        "下个标签" => ("chevron-right", green),
        _ => match entry.kind.as_str() {
            "text" => ("document", orange),
            "keys" => ("keyboard", blue),
            "open" => ("arrow-up-right", green),
            "flow" => ("bolt", purple),
            _ => ("command", green),
        },
    };
    if entry.available {
        (glyph, fg, bg)
    } else {
        ("warning", 0x89949d, 0xeff2f5)
    }
}

struct Tab {
    id: String,
    name: String,
    color: Option<u32>,
    items: Vec<usize>,
}
#[derive(Default)]
struct QuickState {
    index: Vec<Search>,
    results: Vec<usize>,
    cursor: usize,
    hovered: Option<usize>,
    query: String,
    tabs: Vec<Tab>,
    tab: usize,
}
impl QuickState {
    fn populate(&mut self, entries: &[Entry], sections: Vec<Section>, remembered: Option<&str>) {
        self.index = entries.iter().map(Search::from_entry).collect();
        let slots: HashMap<_, _> = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.key.as_str(), i))
            .collect();
        self.tabs = vec![Tab {
            id: "all".into(),
            name: "全部".into(),
            color: None,
            items: (0..entries.len()).collect(),
        }];
        for section in sections {
            let items: Vec<_> = section
                .keys
                .iter()
                .filter_map(|k| slots.get(k.as_str()).copied())
                .collect();
            if items.is_empty() {
                continue;
            }
            let terms = format!(
                "{} {}",
                section.name.to_lowercase(),
                phonetic(&section.name)
            );
            for &i in &items {
                self.index[i].pages.push(terms.clone());
            }
            self.tabs.push(Tab {
                id: section.id,
                name: section.name,
                color: section.color,
                items,
            });
        }
        // 分类页始终保留，首次执行出现「最近」时不会挤掉已选中的分类。
        for (kind, name) in [
            ("keys", "按键"),
            ("open", "启动"),
            ("text", "文本"),
            ("flow", "组合"),
        ] {
            let items: Vec<_> = entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| (e.kind == kind && e.key != "builtin:ready").then_some(i))
                .collect();
            if !items.is_empty() && items.len() != entries.len() {
                self.tabs.push(Tab {
                    id: kind.into(),
                    name: name.into(),
                    color: None,
                    items,
                });
            }
        }
        self.tab = remembered
            .and_then(|id| self.tabs.iter().position(|t| t.id == id))
            .or_else(|| self.tabs.iter().position(|t| t.id.starts_with("page:")))
            .unwrap_or(0);
        self.filter(String::new(), entries);
    }
    fn filter(&mut self, query: String, entries: &[Entry]) {
        self.results = if query.trim().is_empty() {
            self.tabs
                .get(self.tab)
                .map(|t| t.items.clone())
                .unwrap_or_default()
        } else {
            matching(&self.index, &query)
        };
        self.cursor = self
            .results
            .iter()
            .position(|&i| entries[i].available)
            .unwrap_or(0);
        self.query = query;
        self.hovered = None;
    }
    fn page(&self) -> usize {
        self.cursor / PAGE
    }
    fn total(&self) -> usize {
        self.results.len().div_ceil(PAGE).max(1)
    }
}
pub struct Quick {
    epoch: u64,
    app: String,
    entries: Vec<Entry>,
    state: QuickState,
    field: Entity<Field>,
    wheel: Option<Instant>,
    last: HashMap<String, String>,
}
impl Quick {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| Field::new("搜索全部动作 · 名称、拼音或别名", cx));
        cx.subscribe(&field, |this, field, _: &Edited, cx| {
            this.state.filter(field.read(cx).text(), &this.entries);
            cx.notify();
        })
        .detach();
        Self {
            epoch: 0,
            app: String::new(),
            entries: vec![],
            state: QuickState::default(),
            field,
            wheel: None,
            last: HashMap::new(),
        }
    }
    pub fn show(&mut self, data: Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        self.epoch = data.epoch;
        self.app = data.app;
        self.entries = data.entries;
        self.state.populate(
            &self.entries,
            data.sections,
            self.last
                .get(&self.app.to_ascii_lowercase())
                .map(String::as_str),
        );
        self.wheel = None;
        self.field.update(cx, |f, cx| f.set("", cx));
        window.focus(&self.field.focus_handle(cx));
        cx.notify();
    }
    fn select_tab(&mut self, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(next) = self.state.tabs.get(tab) {
            if self.last.len() >= 128 {
                self.last.clear();
            }
            self.last
                .insert(self.app.to_ascii_lowercase(), next.id.clone());
            self.state.tab = tab;
            self.clear(window, cx);
        }
    }
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |f, cx| f.set("", cx));
        self.state.filter(String::new(), &self.entries);
        window.focus(&self.field.focus_handle(cx));
        cx.notify();
    }
    fn cycle(&mut self, direction: isize, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.state.tabs.len();
        if n > 0 {
            self.select_tab(
                (self.state.tab as isize + direction).rem_euclid(n as isize) as usize,
                window,
                cx,
            );
        }
    }
    fn go(&mut self, direction: isize, cx: &mut Context<Self>) {
        self.state.cursor = turn(self.state.cursor, self.state.results.len(), direction);
        self.state.hovered = None;
        cx.notify();
    }
    fn pick(&self, slot: usize) {
        if let Some(&i) = self.state.results.get(slot)
            && self.entries[i].available
        {
            send(self.epoch, Action::Pick(self.entries[i].key.clone()));
        }
    }
    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;
        if (mods.control && key != "tab") || mods.platform || mods.alt {
            return;
        }
        // 输入法正在组合时，候选选择、提交与取消都交给输入法。
        if self.field.update(cx, |field, cx| {
            field.marked_text_range(window, cx).is_some()
        }) {
            return;
        }
        let empty = self.state.query.is_empty();
        match key {
            "escape" if !ev.is_held => {
                if empty {
                    send(self.epoch, Action::Hide)
                } else {
                    self.clear(window, cx)
                }
            }
            "enter" if !ev.is_held => self.pick(self.state.cursor),
            "tab" if mods.control || empty => {
                self.cycle(if mods.shift { -1 } else { 1 }, window, cx)
            }
            "tab" => self.go(if mods.shift { -1 } else { 1 }, cx),
            "pageup" => self.go(-1, cx),
            "pagedown" => self.go(1, cx),
            "left" | "right" if !empty => return,
            "left" | "right" | "up" | "down" if !mods.shift => {
                let step = match key {
                    "left" => -1,
                    "right" => 1,
                    "up" => -4,
                    _ => 4,
                };
                self.state.cursor = self
                    .state
                    .cursor
                    .saturating_add_signed(step)
                    .min(self.state.results.len().saturating_sub(1));
                self.state.hovered = None;
                cx.notify();
            }
            _ if !mods.shift
                && let Some(i) = shortcut(key, empty, self.state.page()) =>
            {
                if !ev.is_held {
                    self.pick(i);
                }
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
    fn tile(
        &self,
        slot: usize,
        entry: &Entry,
        width: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (name, color, tint) = badge(entry);
        let selected = self.state.cursor == slot && entry.available;
        let available = entry.available;
        let epoch = self.epoch;
        let key = entry.key.clone();
        let name_label = if entry.key == "builtin:ready" {
            "显示当前时间".into()
        } else {
            entry.title.clone()
        };
        div()
            .id(("quick-action", slot))
            .relative()
            .w(width)
            .h(px(86.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .bg(rgb(if selected { TINT } else { WHITE }))
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(if selected { ACCENT } else { LINE }))
            .on_hover(cx.listener(move |this, hover: &bool, _, cx| {
                if *hover {
                    this.state.hovered = Some(slot)
                } else if this.state.hovered == Some(slot) {
                    this.state.hovered = None
                }
                cx.notify();
            }))
            .when(available, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(TINT)).border_color(rgb(ACCENT)))
                    .active(|s| s.bg(rgb(0xd5f1e9)))
                    .on_click(move |_, _, _| {
                        send(epoch, Action::Pick(key.clone()));
                    })
            })
            .when(available && self.state.query.is_empty(), |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(6.))
                        .top(px(5.))
                        .w(px(16.))
                        .h(px(16.))
                        .rounded(px(4.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(rgb(if selected { 0xd4efe7 } else { 0xf1f4f7 }))
                        .font_family("Segoe UI")
                        .text_size(px(11.))
                        .text_color(rgb(if selected { ACCENT } else { SUBTLE }))
                        .child(KEYS[slot % PAGE]),
                )
            })
            .child(
                div()
                    .size(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(11.))
                    .bg(rgb(tint))
                    .child(icon(name, 22., color)),
            )
            .child(
                div()
                    .max_w(px(89.))
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .truncate()
                    .text_color(rgb(if available { INK } else { 0x8b97a1 }))
                    .child(name_label),
            )
    }
    fn tabs(&self, cx: &mut Context<Self>) -> gpui::Div {
        let state = &self.state;
        let mut bar = div()
            .flex_none()
            .flex()
            .items_center()
            .h(px(42.))
            .pt(px(8.))
            .gap(px(5.));
        if !state.query.trim().is_empty() {
            return bar
                .child(icon("search", 15., ACCENT))
                .child(
                    div()
                        .flex_1()
                        .text_color(rgb(SUBTLE))
                        .child(format!("跨页搜索  ·  {} 个动作", state.results.len())),
                )
                .child(
                    div()
                        .id("clear-search")
                        .px(px(9.))
                        .py(px(5.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0xe6edf1)))
                        .text_color(rgb(ACCENT))
                        .child("返回当前页  Esc")
                        .on_click(cx.listener(|s, _, w, cx| s.clear(w, cx))),
                );
        }
        let n = state.tabs.len();
        let start = state.tab.saturating_sub(1).min(n.saturating_sub(4));
        for (i, t) in state.tabs.iter().enumerate().skip(start).take(4) {
            let selected = i == state.tab;
            let fg = if selected { ACCENT } else { SUBTLE };
            bar = bar.child(
                div()
                    .id(("category", i))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(29.))
                    .px(px(10.))
                    .max_w(px(if n > 4 { 86. } else { 101. }))
                    .min_w(px(0.))
                    .gap(px(5.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_color(rgb(fg))
                    .when(selected, |s| {
                        s.bg(rgb(0xd8f1eb)).font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!selected, |s| s.hover(|s| s.bg(rgb(0xe7ecf1))))
                    .on_click(cx.listener(move |s, _, w, cx| s.select_tab(i, w, cx)))
                    .when_some(t.color, |s, color| {
                        s.child(div().flex_none().size(px(6.)).rounded_full().bg(rgb(color)))
                    })
                    .child(div().truncate().child(t.name.clone()))
                    .when(i == 0, |s| {
                        s.child(div().text_size(px(11.)).child(t.items.len().to_string()))
                    }),
            );
        }
        if n > 4 {
            bar = bar.child(div().flex_1());
            for (dir, glyph) in [(-1, "chevron-left"), (1, "chevron-right")] {
                bar = bar.child(
                    div()
                        .id(("cycle", (dir + 1) as usize))
                        .flex_none()
                        .size(px(26.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0xe7ecf1)))
                        .child(icon(glyph, 15., SUBTLE))
                        .on_click(cx.listener(move |s, _, w, cx| s.cycle(dir, w, cx))),
                );
            }
        }
        bar
    }
    fn page_button(&self, direction: isize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let enabled = self.state.total() > 1;
        let glyph = if direction > 0 {
            "chevron-right"
        } else {
            "chevron-left"
        };
        div()
            .id(glyph)
            .size(px(28.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(LINE))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(TINT)).border_color(rgb(ACCENT)))
                    .on_click(cx.listener(move |this, _, _, cx| this.go(direction, cx)))
            })
            .child(icon(glyph, 15., if enabled { INK } else { 0xb1bdc6 }))
    }
}
impl Render for Quick {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = (window.viewport_size().width - px(60.)) / 4.;
        let epoch = self.epoch;
        let state = &self.state;
        let page = state.page();
        let header = div()
            .h(px(52.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .size(px(28.))
                    .bg(rgb(ACCENT))
                    .rounded(px(9.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("logo", 21., WHITE)),
            )
            .child(
                div()
                    .font_family("Segoe UI")
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Quicker RS"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_color(rgb(SUBTLE))
                    .text_size(px(12.))
                    .child(self.app.clone()),
            )
            .child(
                div()
                    .id("quick-settings")
                    .flex()
                    .items_center()
                    .h(px(29.))
                    .gap(px(5.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0xe6edf1)))
                    .on_click(move |_, _, _| {
                        send(epoch, Action::Manage);
                    })
                    .child(icon("sliders", 16., SUBTLE))
                    .child("管理"),
            )
            .child(
                div()
                    .id("quick-dismiss")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0xf9e4e5)))
                    .on_click(move |_, _, _| {
                        send(epoch, Action::Hide);
                    })
                    .child(icon("close", 17., SUBTLE)),
            );
        let search = div()
            .relative()
            .flex()
            .items_center()
            .w_full()
            .h(px(38.))
            .flex_shrink_0()
            .child(self.field.clone())
            .when(state.query.is_empty(), |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(12.))
                        .top(px(10.))
                        .child(icon("search", 17., SUBTLE)),
                )
            });
        let mut grid = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .mt(px(12.))
            .h(px(274.))
            .flex_shrink_0();
        if state.results.is_empty() {
            let empty = state.query.is_empty();
            grid = grid
                .items_center()
                .justify_center()
                .gap(px(9.))
                .child(icon(if empty { "grid" } else { "search" }, 28., ACCENT))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(15.))
                        .child(if empty {
                            "还没有可用的动作"
                        } else {
                            "没有匹配的动作"
                        }),
                )
                .child(
                    div()
                        .text_color(rgb(SUBTLE))
                        .text_size(px(12.))
                        .child(if empty {
                            "打开管理页添加动作"
                        } else {
                            "试试其他关键词，或按 Esc 清空搜索"
                        }),
                );
        } else {
            let start = page * PAGE;
            for (row, items) in state.results[start..(start + PAGE).min(state.results.len())]
                .chunks(4)
                .enumerate()
            {
                let mut line = div().flex().gap(px(10.)).h(px(86.)).flex_shrink_0();
                for (col, &index) in items.iter().enumerate() {
                    line = line.child(self.tile(
                        start + row * 4 + col,
                        &self.entries[index],
                        width,
                        cx,
                    ));
                }
                grid = grid.child(line);
            }
        }
        let hovered = state
            .hovered
            .and_then(|n| state.results.get(n))
            .map(|&i| &self.entries[i]);
        let hint = if let Some(a) = hovered {
            if a.available {
                a.title.clone()
            } else {
                format!("{} · 暂不可用", a.title)
            }
        } else if state.query.is_empty() {
            "数字键执行   ·   Tab 换组   ·   滚轮翻页".to_owned()
        } else {
            format!("{} 个匹配    ·    回车执行", state.results.len())
        };
        let footer = div()
            .flex_1()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_color(rgb(SUBTLE))
            .text_size(px(12.))
            .child(icon(
                if hovered.is_some() {
                    "bolt"
                } else {
                    "keyboard"
                },
                16.,
                SUBTLE,
            ))
            .child(div().flex_1().min_w(px(0.)).truncate().child(hint))
            .child(self.page_button(-1, cx))
            .child(
                div()
                    .font_family("Segoe UI")
                    .text_color(rgb(INK))
                    .font_weight(FontWeight::MEDIUM)
                    .child(format!("{} / {}", page + 1, state.total())),
            )
            .child(self.page_button(1, cx));
        div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .px(px(14.))
            .bg(rgb(0xf6f8fa))
            .font_family("Microsoft YaHei UI")
            .text_color(rgb(INK))
            .text_size(px(13.))
            .capture_key_down(cx.listener(Self::key))
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, w, cx| {
                let delta = event.delta.pixel_delta(px(20.)).y;
                if delta != px(0.)
                    && this
                        .wheel
                        .is_none_or(|at| at.elapsed() >= Duration::from_millis(130))
                {
                    this.wheel = Some(Instant::now());
                    let dir = if delta < px(0.) { 1 } else { -1 };
                    if this.state.query.is_empty()
                        && (event.modifiers.shift || this.state.total() == 1)
                    {
                        this.cycle(dir, w, cx);
                    } else {
                        this.go(dir, cx);
                    }
                }
                cx.stop_propagation();
            }))
            .child(header)
            .child(search)
            .child(self.tabs(cx))
            .child(grid)
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panel_and_builtin_badges_are_shared_and_id_is_searchable() {
        let mut item = Entry {
            key: "Panel:Editor-42".into(),
            title: "编辑器".into(),
            kind: "panel".into(),
            detail: "".into(),
            available: true,
        };
        assert_eq!(badge(&item).0, "grid");
        assert_eq!(matching(&[Search::from_entry(&item)], "editor-42"), [0]);
        item.kind = "flow".into();
        item.key = "builtin:ready".into();
        assert_eq!(badge(&item).0, "clock");
    }
    #[test]
    fn exact_aliases_precede_substrings_without_changing_the_initial_order() {
        let index = [
            Search {
                title: "新建".into(),
                detail: "open calc".into(),
                pages: vec![],
            },
            Search {
                title: "计算器".into(),
                detail: "calc jsq".into(),
                pages: vec![],
            },
            Search {
                title: "calc".into(),
                detail: "".into(),
                pages: vec![],
            },
        ];
        assert_eq!(matching(&index, ""), [0, 1, 2]);
        assert_eq!(matching(&index, "CALC"), [2, 0, 1]);
        assert_eq!(matching(&index, "计  JSQ"), [1]);
        assert!(matching(&index, "missing").is_empty());
    }
    #[test]
    fn sections_restore_by_identity_filter_across_pages_and_reset_selection() {
        let entries: Vec<_> = (0..15)
            .map(|n| Entry {
                key: format!("local:{n}"),
                title: if n == 14 {
                    "会议签名".into()
                } else {
                    format!("动作 {n}")
                },
                detail: String::new(),
                kind: "text".into(),
                available: true,
            })
            .collect();
        let pages = vec![
            Section {
                id: "page:word.exe:工作".into(),
                name: "工作".into(),
                keys: vec!["local:14".into(), "local:0".into()],
                color: None,
            },
            Section {
                id: "next:account:_global:g".into(),
                name: "全局".into(),
                keys: vec!["local:0".into(), "local:8".into()],
                color: None,
            },
            Section {
                id: "lost".into(),
                name: "失效".into(),
                keys: vec!["other".into()],
                color: None,
            },
        ];
        let mut state = QuickState::default();
        state.populate(&entries, pages.clone(), None);
        assert_eq!(state.results, [14, 0]);
        assert_eq!(state.tabs.len(), 3);
        state.tab = 0;
        state.filter(String::new(), &entries);
        state.cursor = 13;
        state.hovered = Some(13);
        state.populate(&entries, pages, Some("next:account:_global:g"));
        assert_eq!(state.cursor, 0);
        assert_eq!(state.hovered, None);
        assert_eq!(state.results, [0, 8]);
        for query in ["hyqm", "huiyiqianming", "工作 签名"] {
            state.filter(query.into(), &entries);
            assert_eq!(state.results, [14]);
        }
        state.filter("工作 全局".into(), &entries);
        assert!(state.results.is_empty());
        state.filter(String::new(), &entries);
        assert_eq!(state.results, [0, 8]);
        state.populate(&entries, vec![], Some("next:account:_global:g"));
        assert_eq!(state.results.len(), 15);
    }
    #[test]
    fn pagination_wraps_and_digits_only_apply_to_an_empty_query() {
        assert_eq!(turn(0, 13, -1), 12);
        assert_eq!(turn(12, 13, 1), 0);
        assert_eq!(turn(0, 0, 1), 0);
        assert_eq!(shortcut("0", true, 1), Some(21));
        assert_eq!(shortcut("=", true, 0), Some(11));
        assert_eq!(shortcut("1", false, 0), None);
    }
}
