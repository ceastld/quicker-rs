use super::*;
use quicker_windows::config::{Action as Local, Kind};
pub(super) struct Draft {
    original: Option<Box<Local>>,
    name: Entity<Field>,
    value: Entity<Field>,
    alias: Entity<Field>,
    app: Entity<Field>,
    kind: Kind,
    deleting: bool,
}
fn encode(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\r', "\\r")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}
fn decode(s: &str) -> String {
    let mut result = String::new();
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            result.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => result.push('\n'),
            Some('t') => result.push('\t'),
            Some('r') => result.push('\r'),
            Some('\\') => result.push('\\'),
            Some(other) => {
                result.push('\\');
                result.push(other)
            }
            None => result.push('\\'),
        }
    }
    result
}
impl Manager {
    pub(super) fn close_draft(&mut self, cx: &mut Context<Self>) {
        self.draft = None;
        self.notice = None;
        cx.notify()
    }
    pub(super) fn begin_draft(
        &mut self,
        old: Option<Local>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = old.as_ref().map_or(Kind::Text, |v| v.kind);
        let mut make = |hint: &str, read: fn(&Local) -> &String| {
            let e = cx.new(|cx| Field::new(hint, cx));
            if let Some(item) = &old {
                set(&e, read(item), cx)
            }
            e
        };
        let name = make("例如 会议签名", |v| &v.name);
        let value = make("填入动作内容", |v| &v.value);
        let alias = make("例如 qm signature", |v| &v.alias);
        let app = make("所有应用", |v| &v.app);
        if let Some(item) = &old
            && item.kind == Kind::Text
        {
            set(&value, &encode(&item.value), cx)
        }
        window.focus(&name.focus_handle(cx));
        self.draft = Some(Draft {
            original: old.map(Box::new),
            name,
            value,
            alias,
            app,
            kind,
            deleting: false,
        });
        self.notice = None;
        self.recording = false;
        self.remove = false;
        cx.notify()
    }
    pub(super) fn save_draft(&mut self, cx: &mut Context<Self>) {
        let (Some(d), Some(snapshot)) = (&self.draft, &self.data) else {
            return;
        };
        let raw = d.value.read(cx).text();
        let item = Local {
            uid: String::new(),
            name: d.name.read(cx).text().trim().to_owned(),
            kind: d.kind,
            value: if d.kind == Kind::Text {
                decode(&raw)
            } else {
                raw.trim().to_owned()
            },
            app: d.app.read(cx).text().trim().into(),
            alias: d.alias.read(cx).text().trim().into(),
        };
        if let Err(e) = item.validate() {
            self.notice = Some((e, true));
            cx.notify();
            return;
        }
        send(
            snapshot.epoch,
            Action::Local(d.original.clone(), Some(Box::new(item))),
        )
    }
    pub(super) fn local_form(&self, mut container: Div, d: &Draft, cx: &mut Context<Self>) -> Div {
        let mut form = col()
            .id("draft")
            .flex_1()
            .min_h(px(0.))
            .px(px(23.))
            .pt(px(21.))
            .pb(px(12.))
            .overflow_y_scroll()
            .child(
                row()
                    .gap(px(10.))
                    .mb(px(14.))
                    .child(icon("edit", 19., ACCENT))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(16.))
                            .child(if d.original.is_some() {
                                "编辑本地动作"
                            } else {
                                "新建本地动作"
                            }),
                    )
                    .child(
                        row()
                            .id("close-draft")
                            .size(px(28.))
                            .rounded(px(6.))
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(WASH)))
                            .child(icon("close", 15., SUB))
                            .on_click(cx.listener(|s, _, _, cx| s.close_draft(cx))),
                    ),
            );
        if d.kind != Kind::Flow {
            let mut tabs = row()
                .bg(rgb(WASH))
                .rounded(px(9.))
                .p(px(3.))
                .mb(px(14.))
                .gap(px(3.));
            for (i, (kind, name)) in [
                (Kind::Text, "输入文本"),
                (Kind::Keys, "发送按键"),
                (Kind::Open, "打开目标"),
            ]
            .into_iter()
            .enumerate()
            {
                let active = d.kind == kind;
                tabs = tabs.child(
                    row()
                        .id(("kind", i))
                        .text_size(px(13.))
                        .h(px(32.))
                        .rounded(px(7.))
                        .justify_center()
                        .flex_1()
                        .cursor_pointer()
                        .when(active, |s| {
                            s.bg(rgb(WHITE))
                                .text_color(rgb(ACCENT))
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .when(!active, |s| {
                            s.text_color(rgb(SUB)).hover(|s| s.bg(rgb(TINT)))
                        })
                        .child(name)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if let Some(d) = s.draft.as_mut()
                                && d.kind != kind
                            {
                                let text = d.value.read(cx).text();
                                set(
                                    &d.value,
                                    &if kind == Kind::Text {
                                        encode(&text)
                                    } else if d.kind == Kind::Text {
                                        decode(&text)
                                    } else {
                                        text
                                    },
                                    cx,
                                );
                                d.kind = kind;
                                d.deleting = false;
                                s.notice = None;
                            }
                            cx.notify()
                        })),
                );
            }
            form = form.child(tabs);
        }
        for (label, field) in [
            ("动作名称", &d.name),
            (
                match d.kind {
                    Kind::Text => "文本内容",
                    Kind::Keys => "按键组合",
                    Kind::Open => "路径或网址",
                    Kind::Flow => "JSON 源文件",
                },
                &d.value,
            ),
            ("搜索别名", &d.alias),
            ("限定应用", &d.app),
        ] {
            form = form.child(
                div()
                    .mb(px(6.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            );
            if field == &d.value && d.kind == Kind::Flow {
                form = form.child(muted(d.value.read(cx).text()).overflow_hidden());
            } else {
                form = form.child(field.clone())
            }
            if field == &d.value {
                form = form.child(
                    muted(match d.kind {
                        Kind::Text => r"用 \n 换行。内容以明文保存，请勿填密码。",
                        Kind::Keys => "例如 Ctrl+Shift+S，触发后发送至原窗口。",
                        Kind::Open => "例如 notepad.exe 或 https://example.org",
                        Kind::Flow => "源文件原地保留。修改文件后请重载。",
                    })
                    .mt(px(5.)),
                );
            }
            form = form.child(div().h(px(14.)).flex_none());
        }
        container = container.child(form);
        if let Some((s, err)) = &self.notice {
            container = container.child(muted(s.clone()).mx(px(23.)).text_color(rgb(if *err {
                0xb14747
            } else {
                ACCENT
            })));
        }
        let mut bottom = row().gap(px(10.)).px(px(23.)).py(px(18.));
        if d.original.is_some() {
            bottom = bottom.child(
                row()
                    .id("del-local")
                    .cursor_pointer()
                    .h(px(38.))
                    .rounded(px(8.))
                    .px(px(13.))
                    .border_1()
                    .border_color(rgb(LINE))
                    .hover(|s| s.bg(rgb(0xffeeee)))
                    .child(icon("trash", 16., 0xb14747))
                    .when(d.deleting, |s| s.child("确认移除"))
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(d) = s.draft.as_mut() {
                            if d.deleting
                                && let Some(snapshot) = &s.data
                            {
                                send(snapshot.epoch, Action::Local(d.original.clone(), None));
                            }
                            d.deleting = !d.deleting;
                        }
                        cx.notify()
                    })),
            );
        }
        container.child(
            bottom.child(
                row()
                    .id("save-local")
                    .flex_1()
                    .h(px(38.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .bg(rgb(ACCENT))
                    .hover(|s| s.bg(rgb(0x05695e)))
                    .justify_center()
                    .text_color(rgb(WHITE))
                    .child(if d.deleting { "取消" } else { "保存动作" })
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(d) = s.draft.as_mut()
                            && d.deleting
                        {
                            d.deleting = false;
                            cx.notify()
                        } else {
                            s.save_draft(cx)
                        }
                    })),
            ),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_multiline_and_literal_backslashes() {
        for s in ["hi\nthere\r\nok\t", r"c:\new\test", r"a\\b\", r"literal \n"] {
            assert_eq!(s, decode(&encode(s)))
        }
    }
}
