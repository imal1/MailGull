use super::*;

impl Mailbox {
    fn compose_field(
        &self,
        w: &Window,
        key: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        row()
            .h(px(34.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(
                if w.is_window_active() && self.editors[key].read(cx).focus.is_focused(w) {
                    p.focus
                } else {
                    p.border
                },
            ))
            .gap(px(8.))
            .child(text(label, 12.5, p.faint).w(px(42.)).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(26.))
                    .text_size(px(13.))
                    .child(self.editors[key].clone()),
            )
            .when(key == "to", |d| {
                d.child(
                    button(
                        if self.show_cc {
                            "收起"
                        } else {
                            "抄送 / 密送"
                        },
                        Act::ToggleSetting("cc"),
                        p,
                        cx,
                    )
                    .h(px(24.))
                    .text_size(px(11.5)),
                )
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
        let size = w.viewport_size();
        let (right, bottom) = self.layout.composer_inset();
        let short = size.height <= px(620.);
        let expanded = self.expanded_draft && !self.minimized;
        let width = if expanded {
            (size.width * 0.92).min(px(920.))
        } else if self.minimized {
            px(320.)
        } else {
            px(580.).min(size.width - px(32.))
        };
        let mut pane = col()
            .absolute()
            .bottom(if expanded {
                size.height * 0.05 - px(1.)
            } else {
                px(bottom)
            })
            .right(if expanded {
                (size.width - width) * 0.5 - px(1.)
            } else {
                px(right)
            })
            .occlude()
            .rounded_t(px(14.))
            .rounded_b(px(if expanded { 14. } else { 10. }))
            .shadow(vec![
                BoxShadow::new(
                    px(0.),
                    px(12.),
                    rgba(if self.settings.dark {
                        0x01082588
                    } else {
                        0x17346729
                    })
                    .into(),
                )
                .blur_radius(px(44.)),
                BoxShadow::new(px(0.), px(2.), rgba(0x11346521).into()).blur_radius(px(6.)),
            ])
            .w(width)
            .bg(tint(p.sheet, 0.98))
            .overflow_hidden()
            .border_1()
            .border_color(if self.settings.dark {
                rgba(0xdaeaff36)
            } else {
                rgba(0xffffffcc)
            });
        let top = row()
            .h(px(40.))
            .flex_none()
            .gap(px(4.))
            .pl(px(14.))
            .pr(px(8.))
            .bg(if self.settings.dark {
                rgba(0x4597ff32)
            } else {
                rgba(0x2787fa17)
            })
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
                .child(medium(title, 13., p.ink).truncate()),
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
            .child(
                tool(
                    "minimize",
                    if self.minimized { "up" } else { "minus" },
                    if self.minimized {
                        Act::Restore
                    } else {
                        Act::Minimize
                    },
                    p,
                    cx,
                )
                .size(px(26.)),
            )
            .when(!self.minimized, |d| {
                d.child(tool("resize-draft", "expand", Act::ResizeDraft, p, cx).size(px(26.)))
            })
            .child(tool("save-close", "close", Act::SaveDraft, p, cx).size(px(26.)));
        pane = pane.child(top);
        if self.minimized {
            return pane;
        }
        pane = pane.on_drop(cx.listener(|this, files: &ExternalPaths, w, cx| {
            this.perform(Act::AddFiles(files.paths().to_vec()), w, cx);
            cx.stop_propagation();
        }));
        let height = size.height;
        let ai_open = self.ai.action.is_some_and(Assist::edits);
        let fields = if self.show_cc { 4. } else { 2. };
        let regular = (height * 0.24).clamp(px(130.), px(320.))
            + px(130. + fields * 34.)
            + px(if draft.files.is_empty() { 0. } else { 64. })
            + px(if ai_open { 130. } else { 0. });
        pane = pane.h(if expanded {
            height * 0.9
        } else {
            regular.min(height - px(2. * bottom + 16.))
        });
        let mut head =
            col()
                .px(px(14.))
                .flex_none()
                .child(self.compose_field(w, "to", "收件人", cx));
        if self.show_cc {
            head = head
                .child(self.compose_field(w, "cc", "抄送", cx))
                .child(self.compose_field(w, "bcc", "密送", cx));
        }
        head = head.child(self.compose_field(w, "subject", "主题", cx));
        pane = pane.child(head);
        let mut body = col()
            .flex_1()
            .min_h_0()
            .px(px(14.))
            .pt(px(10.))
            .pb(px(6.))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .text_size(px(13.5))
                    .child(self.editors["body"].clone()),
            );
        if !draft.files.is_empty() {
            let mut files = col()
                .id("draft-files")
                .max_h(px(if short { 34. } else { 64. }))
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
                        .h(px(28.))
                        .px(px(8.))
                        .gap(px(6.))
                        .bg(rgb(p.subtle))
                        .rounded(px(6.))
                        .flex_none()
                        .child(icon("paperclip", 13.5, p.blue))
                        .child(
                            click(("preview-draft-file", i), Act::PreviewFile(i), cx)
                                .min_w_0()
                                .flex_1()
                                .child(text(label, 12., p.blue).truncate()),
                        )
                        .child(
                            tool(("remove-file", i), "close", Act::Detach(i), p, cx).size(px(22.)),
                        ),
                );
            }
            body = body.child(files);
        }
        pane = pane.child(body);
        if ai_open {
            pane = pane.child(
                col()
                    .id("compose-answer")
                    .max_h((height * 0.19).min(px(130.)))
                    .overflow_y_scroll()
                    .flex_none()
                    .child(self.answer(cx)),
            );
        }
        let mut controls = row()
            .mx(px(14.))
            .h(px(42.))
            .py(px(6.))
            .gap(px(4.))
            .flex_none()
            .border_t_1()
            .border_color(rgb(p.border))
            .child(
                button(
                    if draft.rich {
                        "切换纯文本"
                    } else {
                        "切换富文本"
                    },
                    Act::ToggleSetting("rich"),
                    p,
                    cx,
                )
                .h(px(26.))
                .text_size(px(12.))
                .bg(rgb(p.chip))
                .text_color(rgb(p.on_chip))
                .px(px(8.)),
            );
        if draft.rich {
            for (name, mark) in [("B", "**"), ("I", "*"), ("U", "__"), ("S", "~~")] {
                let active =
                    self.editors["body"].read(cx).attributes() & mailgull::rich::style(mark) != 0;
                controls = controls.child(
                    click(name, Act::Format(mark), cx)
                        .when(active, |e| e.bg(rgb(p.selected)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(26.))
                        .rounded_full()
                        .aria_selected(active)
                        .hover(move |d| d.bg(rgb(p.hover)))
                        .child(
                            text(name, 12.5, p.icons)
                                .when(name == "B", |e| e.font_weight(FontWeight::BOLD))
                                .when(name == "I", |e| e.italic())
                                .when(name == "U", |e| e.underline())
                                .when(name == "S", |e| e.line_through()),
                        ),
                );
            }
        }
        controls = controls
            .child(tool("draft-preview", "eye", Act::PreviewDraft, p, cx).size(px(26.)))
            .child(spacer())
            .child(
                click("writing", Act::Toggle(Popup::Writing), cx)
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(9.))
                    .h(px(26.))
                    .rounded(px(7.))
                    .bg(rgb(p.chip))
                    .hover(move |d| d.bg(rgb(p.selected)))
                    .child(icon("spark", 14., p.on_chip))
                    .child(text("帮我写", 12., p.on_chip).font_weight(FontWeight::MEDIUM))
                    .child(icon("chev", 12.5, p.on_chip)),
            );
        let actions = row()
            .px(px(14.))
            .py(px(8.))
            .gap(px(4.))
            .flex_none()
            .child(
                row()
                    .bg(rgb(p.blue))
                    .h(px(30.))
                    .flex_none()
                    .rounded_full()
                    .overflow_hidden()
                    .child(
                        click("send", Act::Send(false), cx)
                            .flex()
                            .items_center()
                            .justify_center()
                            .h_full()
                            .pl(px(13.))
                            .pr(px(11.))
                            .gap(px(5.))
                            .tooltip(tooltip(format!(
                                "发送 · ⌘回车 · {}",
                                if self.account() == LOCAL {
                                    "请先连接账号"
                                } else {
                                    self.account()
                                }
                            )))
                            .hover(move |d| d.bg(rgb(mix(p.blue, p.on_primary, 0.08))))
                            .active(move |d| d.bg(rgb(mix(p.blue, p.on_primary, 0.14))))
                            .child(filled_icon("sent", 14., p.on_primary))
                            .child(medium("发送", 12.5, p.on_primary)),
                    )
                    .child(div().h_full().w(px(1.)).bg(tint(p.on_primary, 0.46)))
                    .child(
                        click("schedule", Act::Toggle(Popup::Schedule), cx)
                            .flex()
                            .h_full()
                            .items_center()
                            .pl(px(6.))
                            .pr(px(8.))
                            .tooltip(tooltip("定时发送"))
                            .hover(move |d| d.bg(rgb(mix(p.blue, p.on_primary, 0.08))))
                            .child(icon("chev", 13., p.on_primary)),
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
            .when(
                self.account() == LOCAL
                    || self
                        .directory
                        .accounts
                        .iter()
                        .filter(|id| id.as_str() != LOCAL)
                        .count()
                        > 1,
                |d| {
                    d.child(
                        text(
                            match self.account() {
                                LOCAL => "本地邮箱 · 请先连接账号",
                                a => a,
                            }
                            .to_owned(),
                            11.,
                            p.muted,
                        )
                        .truncate(),
                    )
                },
            )
            .child(tool(
                "discard",
                "trash",
                Act::ConfirmDiscard(draft.id.clone()),
                p,
                cx,
            ));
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
                    .left(px(56.))
                    .top(px(74. + 34. * i as f32))
                    .w(px(340.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .rounded(px(12.))
                    .shadow_lg()
                    .occlude()
                    .bg(rgb(p.sheet))
                    .p(px(4.));
                for (j, address) in contacts.into_iter().enumerate() {
                    list = list.child(
                        click(("contact", j), Act::Contact(key, address.clone()), cx)
                            .flex()
                            .items_center()
                            .h(px(32.))
                            .pl(px(8.))
                            .gap(px(8.))
                            .rounded(px(7.))
                            .hover(move |d| d.bg(rgb(p.hover)))
                            .child(avatar(&address, 22.))
                            .child(text(address, 12.5, p.ink).truncate()),
                    );
                }
                pane = pane.child(list);
            }
        }
        pane
    }
}
