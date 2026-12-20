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
use quicker_windows::bridge::{Action, Entry, Snapshot};
use std::time::{Duration, Instant};

const KEYS: [&str; 12] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "="];
const PAGE: usize = KEYS.len();
const INK: u32 = 0x172b39;
const SUBTLE: u32 = 0x627483;
const ACCENT: u32 = 0x087f70;
const LINE: u32 = 0xe0e6eb;
const TINT: u32 = 0xebf8f5;
const WHITE: u32 = 0xffffff;

struct Search {
    title: String,
    detail: String,
}
impl Search {
    fn from_entry(entry: &Entry) -> Self {
        Self {
            title: entry.title.to_lowercase(),
            detail: format!("{} {}", entry.detail, entry.key).to_lowercase(),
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
        query
            .split_whitespace()
            .all(|term| self.title.contains(term) || self.detail.contains(term))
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

#[derive(Default)]
struct QuickState {
    index: Vec<Search>,
    results: Vec<usize>,
    cursor: usize,
    hovered: Option<usize>,
    query: String,
}
impl QuickState {
    fn filter(&mut self, query: String, entries: &[Entry]) {
        self.results = matching(&self.index, &query);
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
}
impl Quick {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| Field::new("搜索名称、别名或动作 ID", cx));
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
        }
    }
    pub fn show(&mut self, data: Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        self.epoch = data.epoch;
        self.app = data.app;
        self.entries = data.entries;
        self.state.index = self.entries.iter().map(Search::from_entry).collect();
        self.wheel = None;
        self.clear(window, cx);
    }
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |f, cx| f.set("", cx));
        self.state.filter(String::new(), &self.entries);
        window.focus(&self.field.focus_handle(cx));
        cx.notify();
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
        if mods.control || mods.platform || mods.alt {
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
            "tab" => self.go(if mods.shift { -1 } else { 1 }, cx),
            "pageup" => self.go(-1, cx),
            "pagedown" => self.go(1, cx),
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
            "数字键执行    ·    滚轮翻页".to_owned()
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
            .rounded(px(16.))
            .bg(rgb(0xf6f8fa))
            .border_1()
            .border_color(rgb(0xd6dfe6))
            .font_family("Microsoft YaHei UI")
            .text_color(rgb(INK))
            .text_size(px(13.))
            .capture_key_down(cx.listener(Self::key))
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(20.)).y;
                if delta != px(0.)
                    && this
                        .wheel
                        .is_none_or(|at| at.elapsed() >= Duration::from_millis(130))
                {
                    this.wheel = Some(Instant::now());
                    this.go(if delta < px(0.) { 1 } else { -1 }, cx);
                }
                cx.stop_propagation();
            }))
            .child(header)
            .child(search)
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
            },
            Search {
                title: "计算器".into(),
                detail: "calc jsq".into(),
            },
            Search {
                title: "calc".into(),
                detail: "".into(),
            },
        ];
        assert_eq!(matching(&index, ""), [0, 1, 2]);
        assert_eq!(matching(&index, "CALC"), [2, 0, 1]);
        assert_eq!(matching(&index, "计  JSQ"), [1]);
        assert!(matching(&index, "missing").is_empty());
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
