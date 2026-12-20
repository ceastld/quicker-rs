//! 动作页只保存有序引用。所有编辑先进入草稿，在常驻端比对配置版本后一起提交。
use super::*;
use quicker_windows::config::Page;
use std::collections::HashMap;

pub(super) struct Editor {
    original: Vec<Page>,
    items: Vec<Page>,
    active: usize,
    name: Entity<Field>,
    app: Entity<Field>,
    pub(super) search: Entity<Field>,
    confirm: bool,
    pending: bool,
    note: Option<(String, bool)>,
}
impl Editor {
    fn install(&mut self, pages: &[Page], cx: &mut Context<Manager>) {
        self.original = pages.to_vec();
        self.items = pages.to_vec();
        self.pending = false;
        let index = self.active.min(self.items.len().saturating_sub(1));
        self.select(index, cx);
    }
    fn select(&mut self, index: usize, cx: &mut Context<Manager>) {
        self.active = index;
        self.confirm = false;
        self.note = None;
        let item = self.items.get(index);
        set(&self.name, item.map_or("", |p| p.name.as_str()), cx);
        set(&self.app, item.map_or("", |p| p.app.as_str()), cx);
        set(&self.search, "", cx);
    }
    fn edit(&mut self, change: impl FnOnce(&mut Page)) {
        if let Some(p) = self.items.get_mut(self.active) {
            self.confirm = false;
            self.note = None;
            change(p)
        }
    }
    fn move_page(&mut self, delta: isize) {
        let i = self.active;
        if let Some(j) = i.checked_add_signed(delta)
            && j < self.items.len()
        {
            self.items.swap(i, j);
            self.active = j;
            self.confirm = false;
            self.note = None;
        }
    }
}
fn control(
    id: impl Into<gpui::ElementId>,
    glyph: &'static str,
    caption: &'static str,
    primary: bool,
    cx: &mut Context<Manager>,
    run: impl Fn(&mut Manager, &mut Window, &mut Context<Manager>) + 'static,
) -> gpui::Stateful<Div> {
    let fg = if primary {
        WHITE
    } else if glyph == "trash" {
        0xbb4b55
    } else {
        SUB
    };
    row()
        .id(id)
        .h(px(29.))
        .min_w(px(25.))
        .px(px(if caption.is_empty() { 5. } else { 9. }))
        .flex_none()
        .justify_center()
        .gap(px(5.))
        .rounded(px(7.))
        .cursor_pointer()
        .text_color(rgb(fg))
        .text_size(px(13.))
        .when(primary, |s| {
            s.bg(rgb(ACCENT)).hover(|s| s.bg(rgb(0x066d61)))
        })
        .when(!primary, |s| s.hover(|s| s.bg(rgb(0xe8eef3))))
        .child(icon(glyph, 15., fg))
        .when(!caption.is_empty(), |s| s.child(caption))
        .on_click(cx.listener(move |s, _, w, cx| run(s, w, cx)))
}
impl Manager {
    pub(super) fn open_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pages.is_some() {
            return;
        }
        let Some(d) = self.data.as_ref() else { return };
        self.draft = None;
        self.recording = false;
        self.model = None;
        let name = cx.new(|cx| Field::new("例如 日常办公", cx));
        let app = cx.new(|cx| Field::new("留空为全局，或填程序.exe", cx));
        let search = cx.new(|cx| Field::new("按名称或拼音添加", cx));
        for (field, scope) in [(&name, false), (&app, true)] {
            cx.subscribe(field, move |s, f, _: &Edited, cx| {
                if let Some(ed) = &mut s.pages {
                    let value = f.read(cx).text();
                    ed.edit(|p| if scope { p.app = value } else { p.name = value });
                    cx.notify()
                }
            })
            .detach();
        }
        cx.subscribe(&search, |_, _, _: &Edited, cx| cx.notify())
            .detach();
        let mut ed = Editor {
            original: vec![],
            items: vec![],
            active: 0,
            name,
            app,
            search,
            confirm: false,
            pending: false,
            note: None,
        };
        ed.install(&d.pages, cx);
        self.pages = Some(ed);
        if d.pages.is_empty() {
            self.add_page(window, cx);
        } else {
            window.focus(&self.focus);
        }
        cx.notify();
    }
    pub(super) fn pages_updated(&mut self, cx: &mut Context<Self>) {
        let (Some(d), Some(ed)) = (&self.data, &mut self.pages) else {
            return;
        };
        match d.view {
            View::PageSaved => {
                ed.install(&d.pages, cx);
                ed.note = Some(("已保存，下次呼出面板时生效".into(), false));
            }
            View::Error => {
                ed.pending = false;
                ed.note = Some((d.status.clone(), true));
            }
            _ if ed.original != d.pages => {
                if ed.items == ed.original {
                    ed.install(&d.pages, cx);
                } else {
                    ed.note = Some(("配置已变化，请点「还原」载入最新动作页".into(), true));
                }
            }
            _ => {}
        }
    }
    pub(super) fn add_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.pages else {
            return;
        };
        if ed.pending {
            return;
        }
        let i = ed.items.len();
        ed.items.push(Page::default());
        ed.select(i, cx);
        window.focus(&ed.name.focus_handle(cx));
        cx.notify();
    }
    pub(super) fn save_pages(&mut self, cx: &mut Context<Self>) {
        let (Some(d), Some(ed)) = (&self.data, &mut self.pages) else {
            return;
        };
        if ed.pending || ed.confirm {
            return;
        }
        let mut pages = ed.items.clone();
        for p in &mut pages {
            p.name = p.name.trim().to_owned();
            p.app = p.app.trim().to_owned();
        }
        if ed.original != d.pages {
            ed.note = Some(("配置已变化，请点「还原」载入最新动作页".into(), true));
        } else if let Err(err) = Page::validate(&pages) {
            ed.note = Some((err, true));
        } else {
            ed.pending = true;
            send(d.epoch, Action::Pages(ed.original.clone(), pages))
        }
        cx.notify();
    }
    fn edit_pages(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Editor, &mut Context<Self>),
    ) {
        if let Some(ed) = &mut self.pages
            && !ed.pending
        {
            change(ed, cx);
            cx.notify();
        }
    }
    fn page_list(&self, ed: &Editor, cx: &mut Context<Self>) -> Div {
        let mut list = col()
            .id("custom-page-list")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .gap(px(5.));
        for (i, p) in ed.items.iter().enumerate() {
            let selected = ed.active == i;
            let scope = if p.app.is_empty() {
                "全局"
            } else {
                p.app.as_str()
            };
            list = list.child(
                col()
                    .id(("choose-page", i))
                    .h(px(60.))
                    .flex_none()
                    .gap(px(4.))
                    .justify_center()
                    .rounded(px(9.))
                    .px(px(11.))
                    .cursor_pointer()
                    .when(selected, |s| s.bg(rgb(TINT)).text_color(rgb(ACCENT)))
                    .when(!selected, |s| s.hover(|s| s.bg(rgb(WASH))))
                    .child(
                        row()
                            .gap(px(7.))
                            .child(icon(
                                if p.app.is_empty() { "globe" } else { "monitor" },
                                15.,
                                if selected { ACCENT } else { SUB },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(if p.name.is_empty() {
                                        "新动作页".to_owned()
                                    } else {
                                        p.name.clone()
                                    }),
                            ),
                    )
                    .child(muted(format!("{scope}  ·  {} 个动作", p.keys.len())).truncate())
                    .on_click(
                        cx.listener(move |s, _, _, cx| s.edit_pages(cx, |ed, cx| ed.select(i, cx))),
                    ),
            );
        }
        col()
            .w(px(179.))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(rgb(LINE))
            .px(px(11.))
            .pt(px(14.))
            .pb(px(13.))
            .gap(px(12.))
            .child(
                row()
                    .justify_between()
                    .pl(px(8.))
                    .child(muted("我的动作页"))
                    .child(control(
                        "new-page",
                        "plus",
                        "新建",
                        false,
                        cx,
                        Self::add_page,
                    )),
            )
            .child(list)
            .child(
                muted("专属页排在全局页前面。空页在面板上自动隐藏。")
                    .px(px(7.))
                    .line_height(px(20.)),
            )
    }
    fn page_contents(&self, ed: &Editor, page: &Page, d: &Snapshot, cx: &mut Context<Self>) -> Div {
        let index: HashMap<_, _> = d.entries.iter().map(|e| (e.key.as_str(), e)).collect();
        let mut selected = col()
            .id(("page-members", ed.active))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll();
        if page.keys.is_empty() {
            selected = selected.child(
                col()
                    .flex_1()
                    .gap(px(9.))
                    .items_center()
                    .justify_center()
                    .child(icon("grid", 26., 0x91a7b3))
                    .child(muted("从右边选择要放入的动作")),
            );
        }
        for (i, key) in page.keys.iter().enumerate() {
            let item = index.get(key.as_str());
            selected = selected.child(
                row()
                    .flex_none()
                    .h(px(44.))
                    .gap(px(4.))
                    .px(px(5.))
                    .rounded(px(7.))
                    .hover(|s| s.bg(rgb(WASH)))
                    .child(muted((i + 1).to_string()).w(px(20.)))
                    .when_some(item, |s, e| s.child(tile(e, 26.)))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .min_w(px(0.))
                            .text_size(px(13.))
                            .child(item.map_or_else(|| "未加载的动作".into(), |e| label(e))),
                    )
                    .when(i > 0, |s| {
                        s.child(control(
                            ("member-up", i),
                            "up",
                            "",
                            false,
                            cx,
                            move |s, _, cx| {
                                s.edit_pages(cx, |ed, _| ed.edit(|p| p.keys.swap(i, i - 1)))
                            },
                        ))
                    })
                    .when(i + 1 < page.keys.len(), |s| {
                        s.child(control(
                            ("member-down", i),
                            "down",
                            "",
                            false,
                            cx,
                            move |s, _, cx| {
                                s.edit_pages(cx, |ed, _| ed.edit(|p| p.keys.swap(i, i + 1)))
                            },
                        ))
                    })
                    .child(control(
                        ("member-remove", i),
                        "minus",
                        "",
                        false,
                        cx,
                        move |s, _, cx| {
                            s.edit_pages(cx, |ed, _| {
                                ed.edit(|p| {
                                    p.keys.remove(i);
                                })
                            })
                        },
                    )),
            );
        }
        let q = ed.search.read(cx).text().to_lowercase();
        let taken: HashSet<_> = page.keys.iter().collect();
        let candidates: Vec<_> = d
            .entries
            .iter()
            .enumerate()
            .filter(|(i, e)| {
                e.available
                    && e.kind != "panel"
                    && !taken.contains(&e.key)
                    && q.split_whitespace()
                        .all(|term| self.terms[*i].contains(term))
            })
            .collect();
        let mut library = col()
            .id("add-to-page")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll();
        if candidates.is_empty() {
            library = library.child(muted("没有可添加的动作").m(px(12.)));
        }
        for (i, e) in candidates.iter().take(150) {
            let key = e.key.clone();
            let source = if key.starts_with("next:") {
                "Next"
            } else {
                category(e)
            };
            library = library.child(
                row()
                    .id(("add-member", *i))
                    .flex_none()
                    .h(px(44.))
                    .gap(px(7.))
                    .px(px(7.))
                    .cursor_pointer()
                    .rounded(px(7.))
                    .hover(|s| s.bg(rgb(TINT)))
                    .child(tile(e, 27.))
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .text_size(px(13.))
                            .truncate()
                            .child(label(e)),
                    )
                    .child(muted(source))
                    .child(icon("plus", 16., ACCENT))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.edit_pages(cx, |ed, _| {
                            ed.edit(|p| {
                                if !p.keys.contains(&key) {
                                    p.keys.push(key.clone());
                                }
                            })
                        })
                    })),
            );
        }
        if candidates.len() > 150 {
            library = library.child(muted("已显示前 150 项，请搜索更多动作"));
        }
        let card = || {
            col()
                .min_w(px(0.))
                .flex_1()
                .h_full()
                .p(px(9.))
                .rounded(px(12.))
                .border_1()
                .border_color(rgb(LINE))
        };
        row()
            .flex_1()
            .min_h(px(0.))
            .gap(px(13.))
            .child(
                card()
                    .child(
                        row()
                            .flex_none()
                            .h(px(42.))
                            .px(px(6.))
                            .justify_between()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("页内顺序"))
                            .child(muted(format!("{} 个动作", page.keys.len()))),
                    )
                    .child(selected),
            )
            .child(
                card()
                    .child(row().flex_none().h(px(42.)).child(ed.search.clone()))
                    .child(library),
            )
    }
    pub(super) fn pages_view(&self, ed: &Editor, d: &Snapshot, cx: &mut Context<Self>) -> Div {
        let mut body = col()
            .h_full()
            .min_w(px(0.))
            .flex_1()
            .px(px(19.))
            .py(px(15.))
            .gap(px(12.));
        if let Some(p) = ed.items.get(ed.active) {
            let caption = if ed.confirm {
                "确认移除"
            } else {
                "移除页"
            };
            body = body
                .child(
                    row()
                        .h(px(32.))
                        .flex_none()
                        .gap(px(4.))
                        .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(
                            if ed.confirm {
                                "只移除页面，保留所有动作"
                            } else {
                                "页面设置"
                            },
                        ))
                        .when(ed.confirm, |s| {
                            s.child(control(
                                "cancel-remove-page",
                                "close",
                                "取消",
                                false,
                                cx,
                                |s, _, cx| s.edit_pages(cx, |ed, _| ed.confirm = false),
                            ))
                        })
                        .when(!ed.confirm && ed.active > 0, |s| {
                            s.child(control(
                                "move-page-up",
                                "up",
                                "上移",
                                false,
                                cx,
                                |s, _, cx| s.edit_pages(cx, |ed, _| ed.move_page(-1)),
                            ))
                        })
                        .when(!ed.confirm && ed.active + 1 < ed.items.len(), |s| {
                            s.child(control(
                                "move-page-down",
                                "down",
                                "下移",
                                false,
                                cx,
                                |s, _, cx| s.edit_pages(cx, |ed, _| ed.move_page(1)),
                            ))
                        })
                        .child(control(
                            "remove-page",
                            "trash",
                            caption,
                            false,
                            cx,
                            |s, _, cx| {
                                s.edit_pages(cx, |ed, cx| {
                                    if ed.confirm {
                                        ed.items.remove(ed.active);
                                        ed.select(
                                            ed.active.min(ed.items.len().saturating_sub(1)),
                                            cx,
                                        );
                                    } else {
                                        ed.confirm = true;
                                    }
                                })
                            },
                        )),
                )
                .child(
                    row()
                        .flex_none()
                        .h(px(61.))
                        .gap(px(13.))
                        .child(
                            col()
                                .flex_1()
                                .min_w(px(0.))
                                .gap(px(5.))
                                .child(muted("页名"))
                                .child(ed.name.clone()),
                        )
                        .child(
                            col()
                                .flex_1()
                                .min_w(px(0.))
                                .gap(px(5.))
                                .child(muted("限定应用"))
                                .child(ed.app.clone()),
                        ),
                )
                .child(self.page_contents(ed, p, d, cx));
        } else {
            body = body.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap(px(14.))
                    .child(icon("stack", 32., ACCENT))
                    .child(muted("把常用动作放在同一页"))
                    .child(control(
                        "create-first-page",
                        "plus",
                        "新建动作页",
                        true,
                        cx,
                        Self::add_page,
                    )),
            );
        }
        let (msg, error) = ed.note.clone().unwrap_or_else(|| {
            (
                if ed.items != ed.original {
                    "有未保存的更改   ·   Ctrl+S"
                } else {
                    "面板会自动过滤当前应用不可用的动作"
                }
                .to_owned(),
                false,
            )
        });
        body = body.child(
            row()
                .h(px(34.))
                .flex_none()
                .gap(px(9.))
                .child(
                    muted(msg)
                        .text_color(rgb(if error { 0xba4955 } else { SUB }))
                        .min_w(px(0.))
                        .flex_1()
                        .truncate(),
                )
                .child(control(
                    "reset-pages",
                    "undo",
                    "还原",
                    false,
                    cx,
                    |s, _, cx| {
                        if let (Some(ed), Some(d)) = (&mut s.pages, &s.data)
                            && !ed.pending
                        {
                            ed.install(&d.pages, cx);
                            cx.notify();
                        }
                    },
                ))
                .child(control(
                    "save-pages",
                    "check",
                    if ed.pending {
                        "保存中"
                    } else {
                        "保存更改"
                    },
                    true,
                    cx,
                    |s, _, cx| s.save_pages(cx),
                )),
        );
        row()
            .flex_1()
            .min_h(px(0.))
            .child(self.page_list(ed, cx))
            .child(body)
    }
}
