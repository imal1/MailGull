use super::*;

impl Mailbox {
    fn compose_field(&self, key: &'static str, label: &'static str, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        row()
            .h(px(39.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(p.border))
            .gap(px(9.))
            .child(text(label, 13., p.muted).w(px(50.)).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(34.))
                    .child(self.editors[key].clone()),
            )
            .when(key == "to", |d| {
                d.child(button(
                    if self.show_cc {
                        "收起"
                    } else {
                        "抄送 / 密送"
                    },
                    Act::ToggleSetting("cc"),
                    p,
                    cx,
                ))
            })
    }
    pub(super) fn compose_view(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let Some(draft) = &self.draft else {
            return div();
        };
        let subject = self.get("subject", cx);
        let title = if subject.trim().is_empty() {
            "新邮件".into()
        } else {
            subject
        };
        let mut pane = col()
            .absolute()
            .bottom(px(0.))
            .right(px(33.))
            .occlude()
            .rounded_t(px(13.))
            .shadow_xl()
            .w(px(if self.minimized { 315. } else { 590. }))
            .bg(rgb(p.sheet))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(p.border));
        let top = row()
            .h(px(43.))
            .flex_none()
            .gap(px(3.))
            .px(px(12.))
            .bg(rgb(p.chip))
            .child(
                click(
                    "composer-title",
                    if self.minimized {
                        Act::Restore
                    } else {
                        Act::Minimize
                    },
                    cx,
                )
                .flex()
                .items_center()
                .h_full()
                .flex_1()
                .min_w_0()
                .pl(px(6.))
                .child(medium(title, 13.5, p.ink).truncate()),
            )
            .when(!self.minimized, |d| {
                d.child(text(
                    if self.dirty {
                        "正在保存…"
                    } else if self.drafts.iter().any(|d| d.id == draft.id) {
                        "已保存"
                    } else {
                        ""
                    },
                    11.,
                    p.faint,
                ))
            })
            .child(tool(
                "minimize",
                if self.minimized { "up" } else { "chev" },
                if self.minimized {
                    Act::Restore
                } else {
                    Act::Minimize
                },
                p,
                cx,
            ))
            .child(tool("save-close", "close", Act::SaveDraft, p, cx));
        pane = pane.child(top);
        if self.minimized {
            return pane;
        }
        pane = pane.on_drop(cx.listener(|this, files: &ExternalPaths, w, cx| {
            this.perform(Act::AddFiles(files.paths().to_vec()), w, cx);
            cx.stop_propagation();
        }));
        let height = w.viewport_size().height;
        pane = pane.h((height - px(54.)).min(px(662.)));
        let mut head = col()
            .px(px(18.))
            .flex_none()
            .child(self.compose_field("to", "收件人", cx));
        if self.show_cc {
            head = head
                .child(self.compose_field("cc", "抄送", cx))
                .child(self.compose_field("bcc", "密送", cx));
        }
        head = head.child(self.compose_field("subject", "主题", cx));
        pane = pane.child(head);
        let mut body = col()
            .flex_1()
            .min_h_0()
            .px(px(19.))
            .pt(px(9.))
            .pb(px(6.))
            .child(div().flex_1().min_h_0().child(self.editors["body"].clone()));
        if !draft.files.is_empty() {
            let mut files = col()
                .id("draft-files")
                .max_h(px(75.))
                .overflow_y_scroll()
                .flex_none()
                .gap(px(3.));
            for (i, path) in draft.files.iter().enumerate() {
                let label = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("附件")
                    .to_string();
                files = files.child(
                    row()
                        .h(px(34.))
                        .px(px(10.))
                        .gap(px(9.))
                        .bg(rgb(p.subtle))
                        .rounded(px(7.))
                        .flex_none()
                        .child(icon("paperclip", 15., p.blue))
                        .child(
                            click(("preview-draft-file", i), Act::PreviewFile(i), cx)
                                .min_w_0()
                                .flex_1()
                                .child(text(label, 12.5, p.blue).truncate()),
                        )
                        .child(tool(("remove-file", i), "close", Act::Detach(i), p, cx)),
                );
            }
            body = body.child(files);
        }
        pane = pane.child(body);
        if self.ai.action.is_some_and(Assist::edits) {
            pane = pane.child(
                col()
                    .id("compose-answer")
                    .max_h((height * 0.23).min(px(180.)))
                    .overflow_y_scroll()
                    .flex_none()
                    .child(self.answer(cx)),
            );
        }
        let mut controls = row().px(px(16.)).h(px(41.)).gap(px(1.)).flex_none();
        for (name, mark) in [("B", "**"), ("I", "*"), ("U", "__"), ("S", "~~")] {
            let active =
                self.editors["body"].read(cx).attributes() & mailgull::rich::style(mark) != 0;
            controls = controls.child(
                click(name, Act::Format(mark), cx)
                    .when(active, |e| e.bg(rgb(p.selected)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(29.))
                    .rounded(px(7.))
                    .hover(move |d| d.bg(rgb(p.hover)))
                    .child(
                        text(name, 15., p.ink)
                            .when(name == "B", |e| e.font_weight(FontWeight::BOLD))
                            .when(name == "I", |e| e.italic())
                            .when(name == "U", |e| e.underline())
                            .when(name == "S", |e| e.line_through()),
                    ),
            );
        }
        controls = controls
            .child(sep(p))
            .child(
                button(
                    if draft.rich { "富文本" } else { "纯文本" },
                    Act::ToggleSetting("rich"),
                    p,
                    cx,
                )
                .px(px(7.)),
            )
            .child(tool("draft-preview", "eye", Act::PreviewDraft, p, cx))
            .child(spacer())
            .child(icon("spark", 16., p.accent));
        for (name, t) in [
            ("补全", Assist::Complete),
            ("润色", Assist::Polish),
            ("改写", Assist::Friendly),
            ("精简", Assist::Shorten),
            ("校对", Assist::Proofread),
        ] {
            controls = controls.child(
                button(name, Act::Ask(t), p, cx)
                    .text_color(rgb(p.accent))
                    .px(px(8.)),
            );
        }
        let actions = row()
            .px(px(18.))
            .py(px(11.))
            .gap(px(9.))
            .flex_none()
            .child(
                row()
                    .bg(rgb(0x115ec8))
                    .h(px(38.))
                    .rounded_full()
                    .overflow_hidden()
                    .child(
                        click("send", Act::Send(false), cx)
                            .flex()
                            .items_center()
                            .justify_center()
                            .h_full()
                            .px(px(20.))
                            .hover(|d| d.bg(rgb(0x064eab)))
                            .child(medium(
                                if self.account() == DEMO {
                                    "演示发送"
                                } else {
                                    "发送"
                                },
                                14.,
                                0xffffff,
                            )),
                    )
                    .child(div().h(px(23.)).w(px(1.)).bg(rgba(0xffffff66)))
                    .child(
                        click("schedule", Act::Toggle(Popup::Schedule), cx)
                            .flex()
                            .h_full()
                            .items_center()
                            .px(px(11.))
                            .hover(|d| d.bg(rgb(0x064eab)))
                            .child(icon("chev", 14., 0xffffff)),
                    ),
            )
            .child(tool("add-file", "paperclip", Act::Attach, p, cx))
            .child(button("存本机", Act::SaveDraft, p, cx))
            .when(self.gmail(), |d| {
                d.child(button(
                    if self.uploading.is_some() {
                        "同步中…"
                    } else {
                        "存至 Gmail"
                    },
                    Act::SyncDraft,
                    p,
                    cx,
                ))
                .when(!draft.gmail_version.is_empty(), |d| {
                    d.child(button("解除关联", Act::UnlinkDraft, p, cx))
                })
            })
            .child(spacer())
            .child(
                text(
                    match self.account() {
                        LOCAL => "本地邮箱 · 请先连接账号",
                        DEMO => "仅保存在本机",
                        a => a,
                    }
                    .to_owned(),
                    11.5,
                    p.muted,
                )
                .truncate(),
            )
            .child(tool("discard", "trash", Act::Discard, p, cx));
        pane = pane.child(controls).child(divider(p)).child(actions);
        for (i, key) in ["to", "cc", "bcc"].iter().enumerate() {
            if !self.editors[*key].read(cx).focus.is_focused(w) {
                continue;
            }
            let value = self.get(key, cx);
            let find = value
                .rsplit([',', ';', '，'])
                .next()
                .unwrap_or_default()
                .trim();
            if find.is_empty() {
                continue;
            }
            let contacts = self.db.suggestions(find, true).unwrap_or_default();
            if !contacts.is_empty() && !contacts.iter().any(|v| v == find) {
                let mut list = col()
                    .absolute()
                    .left(px(70.))
                    .top(px(81. + 39. * i as f32))
                    .w(px(395.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .rounded(px(12.))
                    .shadow_lg()
                    .occlude()
                    .bg(rgb(p.sheet))
                    .p(px(6.));
                for (j, address) in contacts.into_iter().enumerate() {
                    list = list.child(
                        click(("contact", j), Act::Contact(key, address.clone()), cx)
                            .flex()
                            .items_center()
                            .h(px(39.))
                            .pl(px(9.))
                            .gap(px(12.))
                            .rounded(px(9.))
                            .hover(move |d| d.bg(rgb(p.hover)))
                            .child(avatar(&address, 26.))
                            .child(text(address, 13., p.ink).truncate()),
                    );
                }
                pane = pane.child(list);
            }
        }
        pane
    }
}
