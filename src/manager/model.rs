use super::*;
use quicker_windows::model_profile;
use std::path::PathBuf;

/// 仅用户主动打开设置页时获取配置摘要。密钥不进入动作目录、管道消息或步骤编辑器。
pub(super) struct Editor {
    dir: PathBuf,
    endpoint: Entity<Field>,
    model: Entity<Field>,
    secret: Entity<Field>,
    session: Session,
}

/// 和输入控件分开，避免错误反馈或删除确认沿用到下一份草稿。
#[derive(Default)]
struct Session {
    settings: Option<model_profile::Summary>,
    confirm: bool,
    feedback: Option<(String, bool)>,
}
impl Session {
    fn edited(&mut self) {
        self.confirm = false;
        if self.settings.is_some() {
            self.feedback = None;
        }
    }
    fn loaded(&mut self, settings: model_profile::Summary) {
        self.settings = Some(settings);
        self.edited();
    }
    fn failed(&mut self, code: &str, message: String) {
        self.confirm = false;
        if matches!(code, "MODEL_CONFLICT" | "MODEL_CONFIG") {
            self.settings = None;
        }
        self.feedback = Some((message, true));
    }
}

impl Editor {
    pub(super) fn new(dir: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut editor = Self {
            dir,
            endpoint: cx.new(|cx| Field::new("https://example.org/v1/chat/completions", cx)),
            model: cx.new(|cx| Field::new("服务提供的模型名称", cx)),
            secret: cx.new(|cx| Field::password("本地服务可留空", cx)),
            session: Session::default(),
        };
        for field in [&editor.endpoint, &editor.model, &editor.secret] {
            cx.subscribe(field, |this, _, _: &Edited, cx| {
                this.session.edited();
                cx.notify()
            })
            .detach();
        }
        editor.reload(cx);
        editor
    }

    fn apply(&mut self, settings: model_profile::Summary, cx: &mut Context<Self>) {
        self.endpoint
            .update(cx, |v, cx| v.set(&settings.endpoint, cx));
        self.model.update(cx, |v, cx| v.set(&settings.model, cx));
        self.secret.update(cx, |v, cx| v.set("", cx));
        self.session.loaded(settings);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        match model_profile::summary(&self.dir) {
            Ok(snapshot) => self.apply(snapshot, cx),
            Err(e) => self.session.failed(e.code, e.to_string()),
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.session.confirm = false;
        let Some(snapshot) = self.session.settings.as_ref().filter(|s| !s.damaged) else {
            return;
        };
        let Ok(key) = self.secret.read(cx).password_value() else {
            return;
        };
        let result = model_profile::save(
            &self.dir,
            snapshot.revision,
            &self.endpoint.read(cx).text(),
            &self.model.read(cx).text(),
            key,
            snapshot.has_key && key.is_empty(),
        );
        match result {
            Ok(snapshot) => {
                self.apply(snapshot, cx);
                self.session.feedback = Some(("已保存，下一次运行模型步骤时生效。".into(), false));
            }
            Err(e) => self.session.failed(e.code, e.to_string()),
        }
        cx.notify()
    }
    fn clear(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self
            .session
            .settings
            .as_ref()
            .filter(|s| s.revision.exists())
        else {
            return;
        };
        self.session.feedback = None;
        if self.session.confirm {
            self.session.confirm = false;
            match model_profile::clear(&self.dir, snapshot.revision) {
                Ok(()) => {
                    self.apply(model_profile::Summary::default(), cx);
                    self.session.feedback = Some(("本机模型设置已清除。".into(), false));
                }
                Err(e) => self.session.failed(e.code, e.to_string()),
            }
        } else {
            self.session.confirm = true
        }
        cx.notify()
    }
}
impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut view = col()
            .id("ai-pane")
            .min_h(px(0.))
            .overflow_y_scroll()
            .flex_1()
            .px(px(36.))
            .py(px(28.))
            .child(
                row()
                    .gap(px(13.))
                    .child(
                        row()
                            .size(px(44.))
                            .rounded(px(12.))
                            .justify_center()
                            .bg(rgb(TINT))
                            .child(icon("bolt", 24., ACCENT)),
                    )
                    .child(
                        col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(17.))
                                    .child("连接模型服务"),
                            )
                            .child(muted(
                                "用于摘要、翻译、分类、结构化提取与图像理解。普通动作无需配置。",
                            )),
                    ),
            );
        for (label, field, note) in [
            (
                "接口地址",
                &self.endpoint,
                "使用兼容 Chat Completions 的完整 HTTPS 地址。回环地址支持 HTTP。",
            ),
            ("模型名称", &self.model, "动作只能使用这里指定的模型。"),
            (
                "API 密钥",
                &self.secret,
                if self.session.settings.as_ref().is_some_and(|s| s.has_key) {
                    "已保存。留空保留原密钥，更换接口需要重新填写。"
                } else {
                    "仅当前 Windows 用户可用，使用 DPAPI 加密存储。"
                },
            ),
        ] {
            view = view
                .child(
                    div()
                        .mt(px(19.))
                        .mb(px(7.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label),
                )
                .child(field.clone())
                .child(muted(note).mt(px(5.)));
        }
        let issue = self.secret.read(cx).password_value().err();
        if let Some(reason) = issue {
            view = view.child(muted(reason).mt(px(6.)).text_color(rgb(0xb14747)));
        }
        if self.session.settings.as_ref().is_some_and(|s| s.damaged) {
            view = view.child(
                muted("配置已损坏或无法解密，请确认清除后重新填写。")
                    .mt(px(6.))
                    .text_color(rgb(0xb14747)),
            );
        }
        view = view.child(
            row()
                .mt(px(20.))
                .rounded(px(9.))
                .gap(px(10.))
                .p(px(13.))
                .bg(rgb(WASH))
                .child(icon("warning", 16., SUB))
                .child(muted(
                    "保存时不会联网。动作发送文本或图片前会请求本次授权，服务商可能收费。",
                )),
        );
        let mut controls = row().mt(px(20.)).gap(px(12.));
        if self
            .session
            .settings
            .as_ref()
            .is_some_and(|s| s.revision.exists())
        {
            controls = controls.child(
                row()
                    .id("model-clear")
                    .h(px(38.))
                    .px(px(13.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(LINE))
                    .cursor_pointer()
                    .text_color(rgb(0xb14747))
                    .hover(|s| s.bg(rgb(0xffeeee)))
                    .child(if self.session.confirm {
                        "确认清除"
                    } else {
                        "清除设置"
                    })
                    .on_click(cx.listener(|v, _, _, cx| v.clear(cx))),
            );
        }
        if self.session.settings.is_none() {
            controls = controls.child(
                row()
                    .id("model-reload")
                    .h(px(38.))
                    .px(px(16.))
                    .rounded(px(8.))
                    .bg(rgb(ACCENT))
                    .text_color(rgb(WHITE))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0x05695e)))
                    .child("放弃输入并重新加载")
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.reload(cx);
                        cx.notify()
                    })),
            );
        } else if self.session.confirm
            || (issue.is_none() && self.session.settings.as_ref().is_some_and(|s| !s.damaged))
        {
            controls = controls.child(
                row()
                    .id("model-save")
                    .h(px(38.))
                    .px(px(21.))
                    .rounded(px(8.))
                    .bg(rgb(ACCENT))
                    .text_color(rgb(WHITE))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0x05695e)))
                    .child(if self.session.confirm {
                        "取消"
                    } else {
                        "保存设置"
                    })
                    .on_click(cx.listener(|v, _, _, cx| {
                        if v.session.confirm {
                            v.session.confirm = false;
                            cx.notify()
                        } else {
                            v.save(cx)
                        }
                    })),
            );
        }
        if let Some((msg, error)) = &self.session.feedback {
            controls = controls.child(muted(msg.clone()).flex_1().text_color(rgb(if *error {
                0xb14747
            } else {
                ACCENT
            })));
        }
        view.child(controls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_cancels_clear_confirmation_and_removes_outdated_feedback() {
        let mut page = Session::default();
        page.loaded(model_profile::Summary::default());
        page.confirm = true;
        page.feedback = Some(("已保存".into(), false));
        page.edited();
        assert!(!page.confirm);
        assert!(page.feedback.is_none());
        assert!(page.settings.is_some());
    }

    #[test]
    fn stale_snapshot_requires_reload_even_if_user_continues_typing() {
        let mut page = Session::default();
        for reason in ["MODEL_CONFLICT", "MODEL_CONFIG"] {
            page.loaded(model_profile::Summary::default());
            page.confirm = true;
            page.failed(reason, "请重新加载".into());
            page.edited();
            assert!(!page.confirm);
            assert!(page.settings.is_none());
            assert!(matches!(page.feedback, Some((_, true))));
        }
        page.loaded(model_profile::Summary::default());
        assert!(page.feedback.is_none());
        page.failed("INVALID_INPUT", "请检查输入".into());
        assert!(page.settings.is_some());
        page.edited();
        assert!(page.feedback.is_none());
    }
}
