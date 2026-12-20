//! 动作库和触发器。编辑草稿只保存在这个进程里，最终以常驻端注册并写入的结果为准。
use crate::{
    field::{Edited, Field},
    glyphs::icon,
    quick::badge,
    send,
};
use gpui::{
    Context, Div, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton, Window,
    div, prelude::*, px, rgb,
};
use quicker_windows::bridge::{Action, Binding, Entry, Snapshot, View};
use std::collections::HashSet;

mod local;
mod model;
const INK: u32 = 0x192b39;
const SUB: u32 = 0x637687;
const ACCENT: u32 = 0x087f70;
const LINE: u32 = 0xe6ebf0;
const WASH: u32 = 0xf4f7fa;
const TINT: u32 = 0xe0f4ef;
const WHITE: u32 = 0xffffff;
const TABS: [(&str, &str); 4] = [
    ("grid", "全部动作"),
    ("keyboard", "已绑定"),
    ("folder", "本地动作"),
    ("cloud", "Next 动作"),
];

fn row() -> Div {
    div().flex().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn muted(s: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_color(rgb(SUB))
        .text_size(px(12.))
        .child(s.into())
}
fn label(e: &Entry) -> String {
    match e.key.as_str() {
        "builtin:ready" => "显示当前时间".into(),
        "builtin:panel" => "快捷动作面板".into(),
        _ => e.title.clone(),
    }
}
fn category(e: &Entry) -> &'static str {
    match e.kind.as_str() {
        "panel" => "快捷面板",
        "flow" => "组合动作",
        "open" => "打开目标",
        "text" => "文本输入",
        "keys" => "发送按键",
        _ => "暂不支持",
    }
}
fn token(s: String) -> Div {
    row()
        .h(px(23.))
        .px(px(6.))
        .bg(rgb(WHITE))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(0xdde5eb))
        .font_family("Segoe UI")
        .text_color(rgb(0x536675))
        .text_size(px(12.))
        .child(s)
}
fn tile(e: &Entry, sz: f32) -> Div {
    let (name, fg, bg) = badge(e);
    row()
        .flex_none()
        .justify_center()
        .size(px(sz))
        .rounded(px(sz * 0.27))
        .bg(rgb(bg))
        .child(icon(name, sz * 0.54, fg))
}
fn choice(tab: usize, e: &Entry, bound: bool) -> bool {
    match tab {
        1 => bound,
        2 => e.key.starts_with("file:") || e.key.starts_with("local:"),
        3 => e.key.starts_with("next:"),
        _ => true,
    }
}
fn press(
    id: &'static str,
    glyph: &'static str,
    title: &'static str,
    epoch: u64,
    action: Action,
) -> impl IntoElement {
    row()
        .id(id)
        .h(px(32.))
        .px(px(8.))
        .gap(px(6.))
        .text_size(px(13.))
        .rounded(px(7.))
        .text_color(rgb(SUB))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0xe8edf2)).text_color(rgb(INK)))
        .on_click(move |_, _, _| send(epoch, action.clone()))
        .child(icon(glyph, 16., SUB))
        .when(!title.is_empty(), |s| s.child(title))
}
fn set(field: &Entity<Field>, s: &str, cx: &mut Context<Manager>) {
    field.update(cx, |v, cx| v.set(s, cx))
}
pub struct Manager {
    draft: Option<local::Draft>,
    profile: std::path::PathBuf,
    model: Option<Entity<model::Editor>>,
    data: Option<Snapshot>,
    tab: usize,
    key: String,
    edit: Option<Binding>,
    pending: Option<Binding>,
    focus: FocusHandle,
    search: Entity<Field>,
    trigger: Entity<Field>,
    process: Entity<Field>,
    param: Entity<Field>,
    indices: Vec<usize>,
    counts: [usize; 4],
    remove: bool,
    recording: bool,
    notice: Option<(String, bool)>,
    page: usize,
}
const PAGE: usize = 8;
impl Manager {
    pub fn new(profile: std::path::PathBuf, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| Field::new("搜索名称、别名或动作 ID", cx));
        cx.subscribe(&search, |s, _, _: &Edited, cx| {
            s.page = 0;
            s.filter(cx);
            cx.notify()
        })
        .detach();
        Self {
            profile,
            model: None,
            draft: None,
            data: None,
            tab: 0,
            key: String::new(),
            edit: None,
            pending: None,
            focus: cx.focus_handle(),
            search,
            trigger: cx.new(|cx| Field::new("例如 Ctrl+Alt+K", cx)),
            process: cx.new(|cx| Field::new("所有应用", cx)),
            param: cx.new(|cx| Field::new("选填，传给组合动作", cx)),
            indices: vec![],
            counts: [0; 4],
            remove: false,
            recording: false,
            notice: None,
            page: 0,
        }
    }
    fn filter(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        let bound: HashSet<_> = d.bindings.iter().map(|b| b.target.as_str()).collect();
        let q = self.search.read(cx).text().trim().to_lowercase();
        self.indices.clear();
        self.counts = [0; 4];
        for (i, e) in d.entries.iter().enumerate() {
            let has = bound.contains(e.key.as_str());
            for (t, n) in self.counts.iter_mut().enumerate() {
                *n += choice(t, e, has) as usize
            }
            if choice(self.tab, e, has)
                && (q.is_empty()
                    || format!("{} {} {} {}", label(e), e.title, e.detail, e.key)
                        .to_lowercase()
                        .contains(&q))
            {
                self.indices.push(i)
            }
        }
        self.indices.sort_by_key(|i| {
            let key = d.entries[*i].key.as_str();
            if key == "builtin:panel" {
                0
            } else if bound.contains(key) {
                1
            } else if key.starts_with("file:") {
                2
            } else {
                3
            }
        });
        self.page = self.page.min(self.indices.len().saturating_sub(1) / PAGE);
        if !self.indices.iter().any(|i| d.entries[*i].key == self.key) {
            let k = self
                .indices
                .first()
                .map(|i| d.entries[*i].key.clone())
                .unwrap_or_default();
            let draft = self.draft.take();
            self.select(k, 0, cx);
            self.draft = draft;
        }
    }
    fn edit(&mut self, b: Option<Binding>, cx: &mut Context<Self>) {
        self.recording = false;
        set(&self.trigger, b.as_ref().map_or("", |v| &v.trigger), cx);
        let scope = self
            .data
            .as_ref()
            .and_then(|d| d.local.get(&self.key))
            .map_or("", |v| v.app.as_str());
        set(&self.process, b.as_ref().map_or(scope, |v| &v.app), cx);
        set(&self.param, b.as_ref().map_or("", |v| &v.param), cx);
        self.edit = b;
        self.remove = false;
        self.notice = None;
        cx.notify()
    }
    fn select(&mut self, key: String, n: usize, cx: &mut Context<Self>) {
        self.draft = None;
        let b = self
            .data
            .as_ref()
            .and_then(|d| d.bindings.iter().filter(|b| b.target == key).nth(n))
            .cloned();
        self.key = key;
        self.edit(b, cx)
    }
    fn tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        self.draft = None;
        self.dismiss(cx);
        self.tab = tab;
        self.page = 0;
        self.key.clear();
        set(&self.search, "", cx);
        self.filter(cx);
        cx.notify()
    }
    pub fn show(&mut self, d: Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        let view = d.view;
        let status = d.status.clone();
        let selected = d.selected.clone();
        let first = self.data.is_none();
        self.data = Some(d);
        if matches!(view, View::Imported | View::LocalSaved) {
            self.tab(2, cx);
            self.select(selected, 0, cx);
            self.notice = Some((status.clone(), false));
        } else if view == View::LocalRemoved {
            self.tab(2, cx);
            self.notice = Some((status.clone(), false));
        }
        if view == View::Manage {
            window.focus(&self.focus);
            self.recording = false;
            self.notice = None;
            self.remove = false;
        }
        self.filter(cx);
        if let Some(d) = &self.data
            && let Some(i) = self
                .indices
                .iter()
                .position(|i| d.entries[*i].key == self.key)
        {
            self.page = i / PAGE;
        }
        if view == View::Saved {
            let key = self.key.clone();
            let i = self
                .data
                .as_ref()
                .and_then(|d| {
                    d.bindings
                        .iter()
                        .filter(|b| b.target == key)
                        .position(|b| Some(b) == self.pending.as_ref())
                })
                .unwrap_or_default();
            self.select(key, i, cx);
            self.pending = None;
            self.notice = Some(("已保存更改".into(), false))
        } else if view == View::Error || (first && self.data.as_ref().is_some_and(|s| s.paused)) {
            self.notice = Some((status, true))
        } else if view == View::Refresh
            && !status.starts_with("已预编译")
            && !status.starts_with("点击「登录")
        {
            self.notice = Some((status, false))
        }
        cx.notify()
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(data) = &self.data else { return };
        if !data
            .entries
            .iter()
            .any(|e| e.key == self.key && e.available)
        {
            return;
        }
        let value = Binding {
            target: self.key.clone(),
            trigger: self.trigger.read(cx).text().trim().into(),
            app: self.process.read(cx).text().trim().into(),
            param: self.param.read(cx).text(),
        };
        if value.trigger.is_empty() {
            self.notice = Some(("请先填写快捷键或鼠标组合".into(), true));
            cx.notify();
            return;
        }
        self.pending = Some(value.clone());
        send(data.epoch, Action::Save(self.edit.clone(), value));
    }
    fn record(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.recording {
            return;
        }
        if !self.focus.is_focused(window) {
            self.recording = false;
            cx.notify();
            return;
        }
        let k = &ev.keystroke;
        if !ev.is_held {
            if k.key == "escape" {
                self.recording = false;
            } else if let Some(t) = chord(
                &k.key,
                k.modifiers.control,
                k.modifiers.shift,
                k.modifiers.alt,
                k.modifiers.platform,
            ) {
                set(&self.trigger, &t, cx);
                self.recording = false;
                self.notice = None;
            } else {
                self.notice = Some(("请按带修饰键的组合，例如 Ctrl+Shift+K".into(), true));
            }
            cx.notify();
        }
        window.prevent_default();
        cx.stop_propagation()
    }
    fn key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft.is_some() {
            match ev.keystroke.key.as_str() {
                "escape" => {
                    self.close_draft(cx);
                    window.focus(&self.focus);
                }
                "s" if ev.keystroke.modifiers.control => self.save_draft(cx),
                _ => {}
            }
            return;
        }
        if self.model.is_some() {
            if ev.keystroke.key == "escape" {
                self.dismiss(cx);
                window.focus(&self.focus);
            }
            return;
        }
        let Some(d) = &self.data else { return };
        match ev.keystroke.key.as_str() {
            "escape" if self.remove => {
                self.remove = false;
                cx.notify()
            }
            "escape" if !self.search.read(cx).text().is_empty() => {
                set(&self.search, "", cx);
                self.filter(cx);
                cx.notify()
            }
            "escape" => send(d.epoch, Action::Hide),
            "n" if ev.keystroke.modifiers.control => self.begin_draft(None, window, cx),
            "f" if ev.keystroke.modifiers.control => window.focus(&self.search.focus_handle(cx)),
            "s" if ev.keystroke.modifiers.control => self.save(cx),
            _ => {}
        }
    }
    fn sidebar(&self, d: &Snapshot, cx: &mut Context<Self>) -> Div {
        let ep = d.epoch;
        let brand = row()
            .h(px(78.))
            .gap(px(10.))
            .px(px(9.))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
            .child(
                row()
                    .size(px(32.))
                    .rounded(px(10.))
                    .bg(rgb(ACCENT))
                    .justify_center()
                    .child(icon("logo", 23., WHITE)),
            )
            .child(
                div()
                    .font_family("Segoe UI")
                    .text_size(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .child("Quicker RS"),
            );
        let mut s = col()
            .flex_none()
            .w(px(194.))
            .h_full()
            .bg(rgb(WASH))
            .border_r_1()
            .border_color(rgb(LINE))
            .px(px(12.))
            .child(brand)
            .child(muted("动作库").ml(px(12.)).mt(px(9.)).mb(px(11.)));
        for (i, &(name, title)) in TABS.iter().enumerate() {
            let active = self.model.is_none() && self.tab == i;
            let fg = if active { ACCENT } else { 0x465c6d };
            s = s.child(
                row()
                    .id(("tab", i))
                    .px(px(12.))
                    .gap(px(10.))
                    .mb(px(5.))
                    .h(px(40.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_color(rgb(fg))
                    .when(active, |s| {
                        s.bg(rgb(TINT)).font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |s| s.hover(|s| s.bg(rgb(0xeaf0f4))))
                    .on_click(cx.listener(move |v, _, _, cx| v.tab(i, cx)))
                    .child(icon(name, 17., fg))
                    .child(div().flex_1().child(title))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(if active { ACCENT } else { 0x7b8896 }))
                            .child(self.counts[i].to_string()),
                    ),
            )
        }
        s.child(
            div()
                .mx(px(10.))
                .mt(px(13.))
                .mb(px(16.))
                .h(px(1.))
                .bg(rgb(LINE)),
        )
        .child(
            row()
                .id("studio")
                .gap(px(10.))
                .px(px(12.))
                .h(px(40.))
                .rounded(px(8.))
                .text_color(rgb(0x465c6d))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0xeaf0f4)))
                .child(icon("sliders", 17., 0x465c6d))
                .child(div().flex_1().child("动作设计器"))
                .child(icon("arrow-up-right", 14., SUB))
                .on_click(move |_, _, _| send(ep, Action::Studio)),
        )
        .child(
            row()
                .id("model-settings")
                .gap(px(10.))
                .px(px(12.))
                .h(px(40.))
                .rounded(px(8.))
                .text_color(rgb(0x465c6d))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0xeaf0f4)))
                .when(self.model.is_some(), |s| {
                    s.bg(rgb(TINT)).text_color(rgb(ACCENT))
                })
                .child(icon("bolt", 17., 0x465c6d))
                .child("模型设置")
                .on_click(cx.listener(|s, _, w, cx| {
                    if s.model.is_none() {
                        s.draft = None;
                        s.recording = false;
                        s.model = Some(cx.new(|cx| model::Editor::new(s.profile.clone(), cx)));
                        w.focus(&s.focus);
                        cx.notify();
                    }
                })),
        )
        .child(div().flex_1())
        .child(
            row()
                .id("account")
                .mx(px(1.))
                .mb(px(16.))
                .h(px(55.))
                .gap(px(9.))
                .px(px(7.))
                .rounded(px(9.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0xe8edf2)))
                .on_click(move |_, _, _| send(ep, Action::Account))
                .child(
                    row()
                        .flex_none()
                        .size(px(32.))
                        .rounded_full()
                        .justify_center()
                        .bg(rgb(0xe2e9ef))
                        .child(icon("user", 18., SUB)),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(2.))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(13.))
                                .child(if d.account.is_empty() {
                                    "登录 Next".into()
                                } else {
                                    d.account.clone()
                                }),
                        )
                        .child(muted(if d.account.is_empty() {
                            "同步账号动作"
                        } else {
                            "账号与同步"
                        })),
                )
                .child(icon("chevron-right", 14., SUB)),
        )
    }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.model = None;
        self.recording = false;
        cx.notify();
    }
    fn library(&self, d: &Snapshot, cx: &mut Context<Self>) -> Div {
        let ep = d.epoch;
        let mut body = col()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .px(px(18.))
            .pt(px(17.))
            .pb(px(10.))
            .gap(px(9.))
            .child(
                row()
                    .gap(px(8.))
                    .px(px(3.))
                    .child(div().flex_1().min_w(px(0.)).child(self.search.clone()))
                    .child(
                        row()
                            .id("create-local")
                            .cursor_pointer()
                            .rounded(px(8.))
                            .h(px(38.))
                            .gap(px(4.))
                            .px(px(11.))
                            .text_color(rgb(WHITE))
                            .bg(rgb(ACCENT))
                            .hover(|s| s.bg(rgb(0x05695e)))
                            .on_click(cx.listener(|v, _, w, cx| v.begin_draft(None, w, cx)))
                            .child(icon("plus", 16., WHITE))
                            .child("新建"),
                    )
                    .child(
                        row()
                            .id("import")
                            .cursor_pointer()
                            .rounded(px(8.))
                            .h(px(38.))
                            .gap(px(6.))
                            .px(px(13.))
                            .text_color(rgb(ACCENT))
                            .bg(rgb(0xecf8f5))
                            .hover(|s| s.bg(rgb(TINT)))
                            .on_click(move |_, _, _| send(ep, Action::Import))
                            .child(icon("import", 16., ACCENT))
                            .child("导入"),
                    ),
            );
        let pages = self.indices.len().div_ceil(PAGE);
        let mut list = col()
            .id("list")
            .min_h(px(0.))
            .flex_1()
            .overflow_y_scroll()
            .gap(px(3.));
        for &i in self.indices.iter().skip(self.page * PAGE).take(PAGE) {
            let e = &d.entries[i];
            let key = e.key.clone();
            let select = self.key == key;
            let b: Vec<_> = d.bindings.iter().filter(|b| b.target == key).collect();
            let mut item = row()
                .id(("entry", i))
                .h(px(53.))
                .flex_none()
                .px(px(11.))
                .gap(px(11.))
                .cursor_pointer()
                .rounded(px(9.))
                .on_click(cx.listener(move |v, _, _, cx| v.select(key.clone(), 0, cx)))
                .when(select, |s| s.bg(rgb(0xeaf7f4)))
                .when(!select, |s| s.hover(|s| s.bg(rgb(WASH))))
                .child(tile(e, 33.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .when(select, |s| {
                            s.font_weight(FontWeight::SEMIBOLD).text_color(rgb(ACCENT))
                        })
                        .child(label(e)),
                );
            if d.pinned.contains(&e.key) {
                item = item.child(icon("pin", 14., ACCENT))
            }
            if let Some(first) = b.first() {
                item = item
                    .child(token(first.trigger.clone()))
                    .when(b.len() > 1, |s| s.child(muted(format!("+{}", b.len() - 1))));
            } else {
                item = item.child(
                    muted(if e.available {
                        category(e)
                    } else {
                        "未支持"
                    })
                    .text_color(rgb(0x8594a1)),
                );
            }
            list = list.child(item);
        }
        if self.indices.is_empty() {
            list = list.child(
                col()
                    .h_full()
                    .justify_center()
                    .items_center()
                    .gap(px(11.))
                    .child(icon("search", 28., SUB))
                    .child(match self.tab {
                        2 => "还没有本地动作",
                        3 if d.account.is_empty() => "登录 Next 后可以拉取动作",
                        _ => "没有匹配的动作",
                    })
                    .when(self.tab == 2, |s| {
                        s.child(press(
                            "import-more",
                            "import",
                            "选择本地 JSON",
                            ep,
                            Action::Import,
                        ))
                    })
                    .when(self.tab == 3, |s| {
                        s.child(press(
                            "cloud-more",
                            "cloud",
                            "账号与同步",
                            ep,
                            Action::Account,
                        ))
                    }),
            );
        }
        body = body.child(list);
        let mut footer = row()
            .flex_none()
            .px(px(5.))
            .h(px(34.))
            .gap(px(9.))
            .child(muted(format!("共 {} 个动作", self.indices.len())).flex_1());
        if pages > 1 {
            for back in [true, false] {
                let target = (self.page + if back { pages - 1 } else { 1 }) % pages;
                if !back {
                    footer = footer.child(muted(format!("{}  /  {}", self.page + 1, pages)))
                }
                footer = footer.child(
                    row()
                        .id(if back { "back" } else { "next" })
                        .size(px(28.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(WASH)))
                        .justify_center()
                        .child(icon(
                            if back {
                                "chevron-left"
                            } else {
                                "chevron-right"
                            },
                            15.,
                            SUB,
                        ))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.page = target;
                            if let Some(d) = &s.data
                                && let Some(i) = s.indices.get(target * PAGE)
                            {
                                s.select(d.entries[*i].key.clone(), 0, cx)
                            }
                            cx.notify()
                        })),
                );
            }
        }
        body.child(footer)
    }
    fn inspector(&self, d: &Snapshot, cx: &mut Context<Self>) -> Div {
        let epoch = d.epoch;
        let mut content = col()
            .flex_none()
            .w(px(338.))
            .min_h(px(0.))
            .h_full()
            .border_l_1()
            .border_color(rgb(LINE));
        if let Some(draft) = &self.draft {
            return self.local_form(content, draft, cx);
        }
        let Some(e) = d.entries.iter().find(|e| e.key == self.key) else {
            return content
                .justify_center()
                .items_center()
                .gap(px(11.))
                .child(icon("keyboard", 34., SUB))
                .child(muted("选择动作以设置触发方式"));
        };
        let binding = d.bindings.iter().filter(|b| b.target == e.key);
        let display = if e.key.starts_with("next:") {
            "Next 动作"
        } else if e.key.starts_with("file:") {
            "本地文件"
        } else if e.key.starts_with("local:") {
            "本地动作"
        } else {
            "内置动作"
        };
        let mut head = row().gap(px(10.)).mb(px(20.)).child(tile(e, 42.)).child(
            col()
                .flex_1()
                .min_w(px(0.))
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(label(e)),
                )
                .child(muted(format!("{display}  ·  {}", category(e)))),
        );
        if let Some(local) = d.local.get(&e.key) {
            let local = local.clone();
            head = head.child(
                row()
                    .id("edit-local")
                    .size(px(28.))
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(WASH)))
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.begin_draft(Some(local.clone()), w, cx)),
                    )
                    .child(icon("edit", 16., SUB)),
            );
        }
        if e.available && e.kind != "panel" {
            let key = e.key.clone();
            let pinned = d.pinned.contains(&key);
            head = head.child(
                row()
                    .id("pin-local")
                    .size(px(28.))
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(TINT)))
                    .when(pinned, |s| s.bg(rgb(TINT)))
                    .on_click(move |_, _, _| send(epoch, Action::Pin(key.clone(), !pinned)))
                    .child(icon("pin", 16., if pinned { ACCENT } else { SUB })),
            );
        }
        let mut form = col()
            .id("inspector")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .px(px(23.))
            .pt(px(23.))
            .pb(px(8.))
            .child(head);
        if !e.available {
            form = form.child(muted(e.detail.clone()));
            for (i, b) in binding.enumerate() {
                let key = e.key.clone();
                let b = b.clone();
                let confirming = self.remove && Some(&b) == self.edit.as_ref();
                let desc = format!(
                    "{} · {}",
                    b.trigger,
                    if b.app.is_empty() {
                        "全局"
                    } else {
                        b.app.as_str()
                    }
                );
                form = form.child(
                    row()
                        .gap(px(5.))
                        .mt(px(12.))
                        .child(muted(desc).flex_1().min_w(px(0.)).truncate())
                        .child(
                            row()
                                .id(("unbind", i))
                                .h(px(33.))
                                .px(px(10.))
                                .cursor_pointer()
                                .rounded(px(7.))
                                .bg(rgb(0xffeeee))
                                .text_color(rgb(0xac3838))
                                .text_size(px(12.))
                                .child(if confirming {
                                    "确认移除"
                                } else {
                                    "移除绑定"
                                })
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    if confirming {
                                        send(epoch, Action::Remove(b.clone()));
                                        s.remove = false;
                                    } else {
                                        s.select(key.clone(), i, cx);
                                        s.remove = true
                                    }
                                    cx.notify()
                                })),
                        ),
                );
            }
            if let Some((note, _)) = &self.notice {
                form = form.child(muted(note.clone()).mt(px(15.)))
            }
            return content.child(form);
        }
        let extra = binding.clone().count();
        let key = e.key.clone();
        form = form.child(
            row()
                .mb(px(10.))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("触发方式"),
                )
                .child(
                    row()
                        .id("new")
                        .cursor_pointer()
                        .gap(px(3.))
                        .text_color(rgb(ACCENT))
                        .text_size(px(12.))
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.edit(None, cx);
                            w.focus(&s.trigger.focus_handle(cx))
                        }))
                        .child(icon("plus", 14., ACCENT))
                        .child("新增绑定"),
                ),
        );
        if extra > 1 || self.edit.is_none() && extra == 1 {
            let mut chips = row().flex_wrap().mb(px(11.)).gap(px(5.));
            for (i, b) in binding.enumerate() {
                let k = key.clone();
                let active = Some(b) == self.edit.as_ref();
                chips = chips.child(
                    div()
                        .id(("binding", i))
                        .text_size(px(12.))
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(5.))
                        .bg(rgb(if active { TINT } else { WASH }))
                        .cursor_pointer()
                        .text_color(rgb(if active { ACCENT } else { SUB }))
                        .on_click(cx.listener(move |s, _, _, cx| s.select(k.clone(), i, cx)))
                        .child(if b.app.is_empty() {
                            b.trigger.clone()
                        } else {
                            format!("{} · {}", b.trigger, b.app)
                        }),
                );
            }
            form = form.child(chips);
        }
        form = form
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
            )
            .child(
                muted(if self.recording {
                    "按下新组合键，Esc 取消"
                } else {
                    "支持快捷键、鼠标组合或手势"
                })
                .mt(px(7.))
                .mb(px(10.)),
            );
        let mut samples = row().gap(px(6.)).flex_wrap().mb(px(20.));
        for (i, name) in ["Ctrl+Alt+K", "Shift+X1", "Right:DL"]
            .into_iter()
            .enumerate()
        {
            samples = samples.child(
                row()
                    .id(("sample", i))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .bg(rgb(WASH))
                    .px(px(8.))
                    .py(px(5.))
                    .cursor_pointer()
                    .text_color(rgb(SUB))
                    .hover(|s| s.bg(rgb(TINT)).text_color(rgb(ACCENT)))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        set(&s.trigger, name, cx);
                        w.focus(&s.trigger.focus_handle(cx));
                        s.remove = false;
                        cx.notify()
                    }))
                    .child(name),
            );
        }
        form = form
            .child(samples)
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .mb(px(9.))
                    .child("生效范围"),
            )
            .child(self.process.clone())
            .child(muted("填写进程名可限定应用，如 notepad.exe").mt(px(7.)));
        if e.kind == "flow" {
            form = form
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .mt(px(18.))
                        .mb(px(8.))
                        .child("动作参数"),
                )
                .child(self.param.clone());
        }
        content = content.child(form);
        if let Some((notice, error)) = &self.notice {
            content = content.child(
                div()
                    .text_size(px(12.))
                    .mx(px(23.))
                    .mt(px(6.))
                    .text_color(rgb(if *error { 0xb34747 } else { ACCENT }))
                    .child(notice.clone()),
            );
        }
        let mut foot = row().gap(px(10.)).px(px(23.)).py(px(19.));
        if let Some(b) = &self.edit {
            let b = b.clone();
            foot = foot.child(
                row()
                    .id("delete")
                    .rounded(px(8.))
                    .h(px(38.))
                    .px(px(11.))
                    .cursor_pointer()
                    .gap(px(5.))
                    .text_size(px(13.))
                    .border_1()
                    .border_color(rgb(LINE))
                    .text_color(rgb(0xb14747))
                    .hover(|s| s.bg(rgb(0xffeeee)))
                    .child(icon("trash", 15., if self.remove { 0xb14747 } else { SUB }))
                    .when(self.remove, |s| s.child("确认移除"))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if s.remove {
                            send(epoch, Action::Remove(b.clone()));
                        }
                        s.remove = !s.remove;
                        cx.notify()
                    })),
            );
        }
        content.child(
            foot.child(
                row()
                    .id("save")
                    .cursor_pointer()
                    .gap(px(7.))
                    .h(px(38.))
                    .rounded(px(8.))
                    .bg(rgb(ACCENT))
                    .text_color(rgb(WHITE))
                    .hover(|s| s.bg(rgb(0x05695e)))
                    .justify_center()
                    .flex_1()
                    .child(icon(
                        if self.remove { "close" } else { "check" },
                        16.,
                        WHITE,
                    ))
                    .child(if self.remove {
                        "取消"
                    } else {
                        "保存绑定"
                    })
                    .on_click(cx.listener(|s, _, _, cx| {
                        if s.remove {
                            s.remove = false;
                            cx.notify()
                        } else {
                            s.save(cx)
                        }
                    })),
            ),
        )
    }
}
impl Render for Manager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = row()
            .size_full()
            .bg(rgb(WHITE))
            .font_family("Microsoft YaHei UI")
            .text_color(rgb(INK))
            .text_size(px(14.))
            .border_1()
            .border_color(rgb(0xcbd7df))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::record))
            .on_key_down(cx.listener(Self::key_down));
        let Some(d) = &self.data else { return root };
        let ep = d.epoch;
        let status = if d.syncing {
            "正在同步"
        } else if d.paused {
            "已暂停"
        } else {
            "监听中"
        };
        let bar = row()
            .flex_none()
            .h(px(70.))
            .px(px(21.))
            .gap(px(9.))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                row()
                    .flex_1()
                    .h_full()
                    .gap(px(14.))
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::BOLD)
                            .child(if self.model.is_some() {
                                "模型设置"
                            } else {
                                TABS[self.tab].1
                            }),
                    )
                    .child(
                        row()
                            .gap(px(6.))
                            .px(px(9.))
                            .h(px(24.))
                            .rounded_full()
                            .bg(rgb(if d.paused { 0xfff2df } else { 0xecf8f4 }))
                            .child(div().rounded_full().size(px(6.)).bg(rgb(if d.paused {
                                0xd99434
                            } else {
                                0x17a676
                            })))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(if d.paused { 0xab6916 } else { ACCENT }))
                                    .child(status),
                            ),
                    ),
            )
            .child(press(
                "sync",
                "refresh",
                if self.tab == 3 {
                    "拉取动作"
                } else {
                    "重载"
                },
                ep,
                if self.tab == 3 {
                    Action::Sync
                } else {
                    Action::Reload
                },
            ))
            .child(press(
                "pause",
                if d.paused { "play" } else { "pause" },
                if d.paused { "恢复" } else { "暂停" },
                ep,
                Action::Pause,
            ))
            .child(div().h(px(18.)).w(px(1.)).bg(rgb(LINE)))
            .child(press("close", "close", "", ep, Action::Hide));
        if let Some(editor) = &self.model {
            return root.child(self.sidebar(d, cx)).child(
                col()
                    .flex_1()
                    .h_full()
                    .min_w(px(0.))
                    .child(bar)
                    .child(editor.clone()),
            );
        }
        root.child(self.sidebar(d, cx)).child(
            col().flex_1().min_w(px(0.)).h_full().child(bar).child(
                row()
                    .min_h(px(0.))
                    .flex_1()
                    .child(self.library(d, cx))
                    .child(self.inspector(d, cx)),
            ),
        )
    }
}
fn chord(key: &str, ctrl: bool, shift: bool, alt: bool, win: bool) -> Option<String> {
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
