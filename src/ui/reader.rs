use super::*;
use mailgull::cards::Card;

fn bytes(size: usize) -> String {
    if size >= 1 << 20 {
        format!("{:.1} MB", size as f64 / 1048576.)
    } else if size >= 1024 {
        format!("{:.1} KB", size as f64 / 1024.)
    } else {
        format!("{size} B")
    }
}

impl Mailbox {
    pub(super) fn answer(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let ai = &self.ai;
        let Some(task) = ai.action else {
            return div();
        };
        let mut header = row()
            .gap(px(7.))
            .flex_none()
            .child(icon("spark", 17., p.accent))
            .child(medium(task.title(), 14., p.ink))
            .child(text(
                if ai.loading {
                    "正在本机生成…"
                } else if ai.error {
                    "生成失败"
                } else {
                    "请核对内容"
                },
                11.5,
                if ai.error { p.bad } else { p.muted },
            ))
            .child(spacer());
        if task == Assist::Translate && !ai.error && !ai.loading {
            header = header.child(button(
                if ai.hidden {
                    "显示译文"
                } else {
                    "切回原文"
                },
                Act::ToggleTranslation,
                p,
                cx,
            ));
        }
        if ai.loading {
            header = header.child(button("停止", Act::StopAi, p, cx));
        } else if !ai.error {
            if task.edits() {
                header = header.child(
                    button(
                        if task == Assist::Complete {
                            "插入补全 · Tab"
                        } else {
                            "采纳修改"
                        },
                        Act::UseAi,
                        p,
                        cx,
                    )
                    .bg(rgb(p.selected)),
                );
            }
            header = header.child(button("复制", Act::CopyAi, p, cx));
        }
        header = header.child(tool("dismiss-ai", "close", Act::HideAi, p, cx));
        let mut panel = col()
            .flex_none()
            .mx(px(14.))
            .my(px(6.))
            .px(px(15.))
            .py(px(8.))
            .gap(px(5.))
            .rounded(px(14.))
            .bg(rgb(p.subtle))
            .border_1()
            .border_color(rgb(p.border))
            .child(header);
        if ai.hidden {
            return panel;
        }
        if task == Assist::Overview && !ai.question.is_empty() {
            panel = panel.child(medium(compact(&ai.question, 150), 13., p.ink));
        }
        let body = col()
            .id("answer-text")
            .max_h(px(if task.edits() { 128. } else { 182. }))
            .overflow_y_scroll()
            .text_size(px(14.))
            .line_height(px(22.))
            .text_color(rgb(if ai.error { p.bad } else { p.ink }));
        if task == Assist::Reply && !ai.error {
            for (i, reply) in ai.replies.iter().enumerate() {
                panel = panel.child(
                    click(("suggestion", i), Act::PickReply(i), cx)
                        .flex()
                        .items_center()
                        .p(px(11.))
                        .gap(px(9.))
                        .rounded(px(10.))
                        .bg(rgb(p.sheet))
                        .hover(move |d| d.bg(rgb(p.hover)))
                        .child(text(reply.clone(), 13.5, p.ink).flex_1())
                        .child(icon("reply", 16., p.blue)),
                );
            }
        } else if !ai.output.is_empty()
            && !(task == Assist::Inbox && !ai.error)
            && !(task == Assist::Complete && self.editors["body"].read(cx).suggesting())
        {
            panel = panel.child(body.child(ai.output.clone()));
        }
        if !ai.cards.is_empty() && !ai.loading && !ai.error {
            let mut actions = row().flex_wrap().gap(px(7.));
            for (i, c) in ai.cards.iter().enumerate() {
                actions = actions.child(
                    click(("card-accept", i), Act::AcceptCard(i), cx)
                        .px(px(11.))
                        .py(px(6.))
                        .rounded(px(17.))
                        .bg(rgb(p.selected))
                        .child(medium(
                            format!("保存第 {} 张{}卡片", i + 1, c.kind),
                            12.,
                            p.blue,
                        )),
                );
            }
            panel = panel.child(actions);
        }
        if !ai.error && !ai.loading && !ai.sources.is_empty() && task != Assist::Inbox {
            let unmarked =
                matches!(task, Assist::Summary | Assist::Overview) && ai.citations.is_empty();
            let mut sources = row().flex_wrap().gap(px(5.)).child(text(
                if unmarked {
                    "未标注出处，候选原邮件"
                } else {
                    "原邮件"
                },
                12.,
                p.muted,
            ));
            for (i, &id) in ai.sources.iter().enumerate() {
                if !ai.citations.is_empty() && !ai.citations.contains(&i) {
                    continue;
                }
                sources = sources.child(
                    click(("source", i), Act::AiSource(id), cx)
                        .rounded(px(6.))
                        .px(px(7.))
                        .py(px(2.))
                        .bg(rgb(p.sheet))
                        .hover(move |d| d.bg(rgb(p.selected)))
                        .child(text(format!("[{}]", i + 1), 12., p.blue)),
                );
            }
            panel = panel.child(sources);
        }
        panel
    }

    fn structured_card(&self, original: &Card, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let latest = self
            .db
            .latest_card(&original.key)
            .ok()
            .flatten()
            .map(|(_, card)| card);
        let card = latest.as_ref().unwrap_or(original);
        let mut head = row()
            .gap(px(9.))
            .child(badge(card.kind.clone(), p.blue, p.selected))
            .child(medium(card.title.clone(), 16., p.ink).truncate().min_w_0())
            .when(card.canceled, |d| d.child(badge("已取消", p.bad, p.sheet)))
            .when(card.settled, |d| {
                d.child(badge("已付清", p.positive, p.sheet))
            })
            .child(spacer())
            .child(
                click(
                    format!("latest-{}", card.key),
                    Act::PreviewCard(card.key.clone()),
                    cx,
                )
                .child(text("最新原件", 12., p.blue)),
            );
        if let Some(due) = card.due.filter(|due| !card.canceled && *due > now()) {
            let set = self
                .db
                .conn
                .query_row("SELECT ts FROM reminders WHERE key=?", [&card.key], |row| {
                    row.get(0)
                })
                .ok()
                == Some(due);
            head = head.child(
                click(
                    format!("remind-{}", card.key),
                    Act::Reminder(card.key.clone(), due),
                    cx,
                )
                .flex()
                .items_center()
                .gap(px(5.))
                .rounded_full()
                .p(px(5.))
                .hover(move |d| d.bg(rgb(p.hover)))
                .child(icon("clock", 15., p.blue))
                .child(text(if set { "取消提醒" } else { "提醒我" }, 12., p.blue)),
            );
        }
        let mut fields = row().flex_wrap().gap(px(12.));
        for (label, value) in &card.lines {
            let value = chrono::DateTime::parse_from_rfc3339(value)
                .map(|dt| dt.format("%-m月%-d日 %H:%M %:z").to_string())
                .unwrap_or_else(|_| value.clone());
            fields = fields.child(
                col()
                    .min_w(px(123.))
                    .max_w(px(354.))
                    .pr(px(15.))
                    .gap(px(3.))
                    .child(text(label.clone(), 12., p.muted))
                    .child(medium(value, 14., p.ink)),
            );
        }
        col()
            .max_w(px(800.))
            .my(px(7.))
            .p(px(18.))
            .gap(px(14.))
            .rounded(px(13.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.subtle))
            .child(head)
            .child(fields)
    }

    fn amp(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let form = &self.reader.amp;
        let mut card = col()
            .max_w(px(660.))
            .my(px(10.))
            .gap(px(9.))
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(p.border))
            .p(px(16.))
            .child(
                row()
                    .gap(px(10.))
                    .child(icon("local", 16., p.blue))
                    .child(medium("动态邮件", 15., p.ink))
                    .child(badge("仅在本机交互", p.positive, p.chip)),
            );
        if let Some(slide) = form.slides.get(form.slide) {
            card = card.child(
                row()
                    .gap(px(9.))
                    .bg(rgb(p.subtle))
                    .rounded(px(12.))
                    .p(px(8.))
                    .child(tool("slide-prev", "back", Act::AmpSlide(false), p, cx))
                    .child(text(slide.clone(), 13., p.ink).flex_1().min_w_0())
                    .child(text(
                        format!("{} / {}", form.slide + 1, form.slides.len()),
                        12.,
                        p.muted,
                    ))
                    .child(tool("slide-next", "chev", Act::AmpSlide(true), p, cx)),
            );
        }
        for (i, (title, detail)) in form.panels.iter().enumerate() {
            let open = self.reader.panels.contains(&i);
            card = card.child(
                click(("expand-panel", i), Act::AmpPanel(i), cx)
                    .flex()
                    .items_center()
                    .justify_between()
                    .rounded(px(8.))
                    .bg(rgb(p.subtle))
                    .px(px(11.))
                    .py(px(8.))
                    .child(medium(title.clone(), 13., p.ink))
                    .child(icon(if open { "up" } else { "chev" }, 14., p.muted)),
            );
            if open {
                card = card.child(text(detail.clone(), 13., p.muted).px(px(10.)));
            }
        }
        for (i, f) in form.fields.iter().enumerate() {
            let label = format!(
                "{}{}",
                if f.label.is_empty() {
                    &f.name
                } else {
                    &f.label
                },
                if f.required { " *" } else { "" }
            );
            let key = format!("amp_{i}");
            card = card.child(match f.kind.as_str() {
                "checkbox" => click(("amp-checkbox", i), Act::AmpToggle(i), cx)
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .py(px(4.))
                    .child(icon(
                        if f.value.is_empty() { "box" } else { "checked" },
                        18.,
                        p.blue,
                    ))
                    .child(text(label, 13., p.ink))
                    .into_any_element(),
                "select" | "radio" => click(("amp-value", i), Act::AmpSelect(i), cx)
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(38.))
                    .child(text(label, 13., p.ink))
                    .child(
                        row()
                            .rounded(px(8.))
                            .px(px(10.))
                            .py(px(6.))
                            .gap(px(15.))
                            .bg(rgb(p.chip))
                            .child(medium(
                                if f.value.is_empty() {
                                    "选择一项".to_string()
                                } else {
                                    f.value.clone()
                                },
                                13.,
                                p.blue,
                            ))
                            .child(icon("chev", 15., p.blue)),
                    )
                    .into_any_element(),
                _ => row()
                    .gap(px(10.))
                    .child(text(label, 13., p.ink).min_w(px(85.)))
                    .child(self.input(&key, if f.kind == "textarea" { 84. } else { 38. }))
                    .into_any_element(),
            });
        }
        if !form.fields.is_empty() {
            card = card.child(
                row()
                    .child(primary("本地校验", Act::AmpCheck, cx))
                    .child(text("不会向发件方提交", 12., p.muted).ml(px(12.))),
            );
        }
        if form.limited {
            card = card.child(text("部分组件仅显示静态内容", 12., p.muted));
        }
        if form.needs_network
            || form.fields.is_empty() && form.panels.is_empty() && form.slides.is_empty()
        {
            card = card.child(text(
                "远程内容与提交已阻止。可阅读邮件静态正文。",
                12.,
                p.muted,
            ));
        }
        card
    }
    fn message_body(&self, m: &Message, last: bool, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let id = m.id;
        let (body, quote) = mime::split_quote(&m.text);
        let mut whole = col()
            .min_w_0()
            .ml(px(if self.narrow && self.settings.split {
                0.
            } else {
                51.
            }))
            .pt(px(13.))
            .pb(px(12.))
            .gap(px(8.));
        if last && !m.amp.is_empty() {
            whole = whole.child(self.amp(cx));
        }
        let translated = self.ai.action == Some(Assist::Translate)
            && !self.ai.error
            && !self.ai.loading
            && !self.ai.hidden
            && self.ai.sources.contains(&id);
        if translated {
            whole = whole.child(
                click(("original", id as u64), Act::ToggleTranslation, cx).child(text(
                    "译文显示在上方 · 查看原文",
                    12.5,
                    p.blue,
                )),
            );
        } else if !body.is_empty() {
            whole = whole.child(
                div()
                    .line_height(px(24.))
                    .text_size(px(14.5))
                    .text_color(rgb(p.ink))
                    .child(highlight(body.trim_end(), &self.page.highlights, p)),
            );
        }
        if !translated && !quote.is_empty() {
            let visible = self.reader.quotes.contains(&id);
            whole = whole.child(
                click(("quote", id as u64), Act::Quote(id), cx)
                    .flex()
                    .items_center()
                    .self_start()
                    .rounded(px(6.))
                    .px(px(10.))
                    .py(px(4.))
                    .bg(rgb(p.chip))
                    .child(text(
                        if visible {
                            "收起引用"
                        } else {
                            "⋯   展开引用"
                        },
                        12.,
                        p.muted,
                    )),
            );
            if visible {
                whole = whole.child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(p.muted))
                        .child(highlight(quote, &self.page.highlights, p))
                        .line_height(px(22.))
                        .border_l_2()
                        .border_color(rgb(p.border))
                        .pl(px(14.)),
                );
            }
        }
        let mut actions = row().gap(px(16.)).my(px(4.)).flex_wrap();
        if m.has(DRAFT) {
            actions = actions.child(
                click(("edit-gmail", id as u64), Act::EditGmail(id), cx).child(medium(
                    if self.settings.mail.is_some() {
                        "编辑本机副本"
                    } else {
                        "继续编辑草稿"
                    },
                    13.,
                    p.blue,
                )),
            );
        }
        if !m.html.is_empty() {
            actions = actions.child(
                click(("view-html", id as u64), Act::ReadHtml(id), cx)
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(icon("eye", 15., p.blue))
                    .child(text("查看排版", 12., p.blue)),
            );
        }
        actions = actions.child(
            click(("copy-body", id as u64), Act::Copy(m.text.clone()), cx).child(text(
                "复制正文",
                12.,
                p.blue,
            )),
        );
        if self.reader.messages.len() > 1 {
            if !m.has(DRAFT) {
                for (caption, all, forward) in [
                    ("回复此邮件", false, false),
                    ("回复全部", true, false),
                    ("转发此邮件", false, true),
                ] {
                    actions = actions.child(
                        click(
                            format!("reply-{id}-{caption}"),
                            Act::ReplyMessage(id, all, forward),
                            cx,
                        )
                        .child(text(caption, 12., p.blue)),
                    );
                }
            }
            actions = actions
                .child(
                    click(
                        ("summarize", id as u64),
                        Act::AskMessage(Assist::Summary, id),
                        cx,
                    )
                    .child(text("摘要此邮件", 12., p.accent)),
                )
                .child(
                    click(
                        ("translate", id as u64),
                        Act::AskMessage(Assist::Translate, id),
                        cx,
                    )
                    .child(text("翻译此邮件", 12., p.accent)),
                );
        }
        if m.headers.contains_key("list-unsubscribe") {
            actions = actions.child(
                click(("unsubscribe", id as u64), Act::ManageSubscription(id), cx).child(text(
                    "取消订阅",
                    12.,
                    p.blue,
                )),
            );
        }
        whole = whole.child(actions);
        if !m.parts.is_empty() {
            let mut parts = row().flex_wrap().gap(px(10.));
            for (i, file) in
                m.parts
                    .iter()
                    .enumerate()
                    .take(if self.show_files { usize::MAX } else { 6 })
            {
                parts = parts.child(
                    row()
                        .w(px(225.))
                        .h(px(62.))
                        .p(px(8.))
                        .gap(px(7.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .child(
                            click(format!("preview-{id}-{i}"), Act::File(id, i, false), cx)
                                .flex()
                                .items_center()
                                .flex_1()
                                .min_w_0()
                                .gap(px(9.))
                                .child(
                                    row()
                                        .size(px(32.))
                                        .justify_center()
                                        .bg(rgb(p.chip))
                                        .rounded(px(9.))
                                        .child(icon("draft", 18., p.blue)),
                                )
                                .child(
                                    col()
                                        .min_w_0()
                                        .flex_1()
                                        .child(medium(file.name.clone(), 13., p.ink).truncate())
                                        .child(text(
                                            format!("{} · 预览", bytes(file.size)),
                                            11.5,
                                            p.muted,
                                        )),
                                ),
                        )
                        .child(tool(
                            format!("download-{id}-{i}"),
                            "download",
                            Act::File(id, i, true),
                            p,
                            cx,
                        )),
                );
            }
            if m.parts.len() > 6 {
                parts = parts.child(click(("files", id as u64), Act::MoreFiles, cx).child(text(
                    if self.show_files {
                        "收起"
                    } else {
                        "显示全部附件"
                    },
                    12.,
                    p.blue,
                )));
            }
            whole = whole
                .child(divider(p))
                .child(medium(format!("{} 个附件", m.parts.len()), 13., p.muted))
                .child(parts);
        }
        whole
    }
    pub(super) fn reader_view(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let r = &self.reader;
        let mut page = col()
            .id(("reader", r.tid as u64))
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .px(px(if self.settings.split { 18. } else { 29. }))
            .pb(px(35.))
            .pt(px(12.));
        let Some(last) = r.messages.last() else {
            return col().flex_1().child(text("该会话已被移除", 14., p.muted));
        };
        let title = r.messages.first().map_or("", |m| m.subject.as_str());
        let mut head = row()
            .flex_wrap()
            .gap(px(10.))
            .mb(px(12.))
            .flex_none()
            .child(
                medium(
                    if title.is_empty() {
                        "（无主题）"
                    } else {
                        title
                    }
                    .to_owned(),
                    if self.settings.split { 20. } else { 23. },
                    p.ink,
                )
                .line_height(px(32.)),
            );
        if last.has(INBOX) {
            head = head.child(badge("收件箱", p.muted, p.chip));
        }
        for (uid, label) in &self.folders {
            if r.messages.iter().any(|m| m.labels.contains(uid)) {
                head = head.child(badge(label.clone(), p.blue, p.chip));
            }
        }
        let mut tools = row().flex_wrap().gap(px(5.)).mb(px(11.)).flex_none();
        for (name, task) in [
            ("会话摘要", Assist::Summary),
            ("翻译", Assist::Translate),
            ("提取卡片", Assist::Card),
        ] {
            tools = tools.child(
                button(name, Act::Ask(task), p, cx)
                    .bg(rgb(p.subtle))
                    .text_color(rgb(p.accent)),
            );
        }
        if let Some(v) = last.snooze.checked_sub(now()).filter(|v| *v > 0) {
            tools = tools.child(text(
                format!("{} 提醒", time_label(now() + v, true)),
                12.,
                p.muted,
            ));
        }
        page = page.child(head).child(tools);
        if self.ai.action.is_some_and(|t| !t.edits()) {
            page = page.child(self.answer(cx));
        }
        let mut cards = BTreeSet::new();
        for c in r.messages.iter().rev().flat_map(|m| &m.cards) {
            if cards.insert(&c.key) {
                page = page.child(self.structured_card(c, cx).flex_none());
            }
        }
        for m in &r.messages {
            let id = m.id;
            let open = r.expanded.contains(&id);
            let mut sender = col()
                .min_w_0()
                .flex_1()
                .gap(px(2.))
                .child(
                    row()
                        .gap(px(8.))
                        .child(medium(display_name(&m.from).to_string(), 14., p.ink).truncate())
                        .when(open, |d| {
                            d.child(text(format!("<{}>", email(&m.from)), 12., p.muted).truncate())
                        }),
                )
                .child(
                    text(
                        if open {
                            format!(
                                "发给 {}{}{}",
                                m.to,
                                if m.cc.is_empty() {
                                    String::new()
                                } else {
                                    format!("　抄送 {}", m.cc)
                                },
                                if m.bcc.is_empty() {
                                    String::new()
                                } else {
                                    format!("　密送 {}", m.bcc)
                                }
                            )
                        } else {
                            compact(&m.text, 110)
                        },
                        12.,
                        p.muted,
                    )
                    .truncate(),
                );
            if open && m.has(DRAFT) {
                sender = sender.child(text(
                    if m.uid.starts_with("local:") {
                        "本地草稿"
                    } else {
                        if self.gmail() {
                            "Gmail 草稿"
                        } else {
                            "服务器草稿"
                        }
                    },
                    12.,
                    p.bad,
                ));
            }
            let star = m.has(STAR);
            let line = click(("expand", id as u64), Act::ToggleMsg(id), cx)
                .flex()
                .items_center()
                .flex_none()
                .gap(px(12.))
                .pt(px(15.))
                .pb(px(4.))
                .child(avatar(&m.from, 39.))
                .child(sender)
                .when(open, |d| {
                    d.child(
                        click(("details", id as u64), Act::Details(id), cx)
                            .tooltip(tooltip("显示邮件详情"))
                            .child(text("详情", 12., p.blue)),
                    )
                })
                .child(
                    text(time_label(m.ts, !self.settings.split), 12., p.muted).whitespace_nowrap(),
                )
                .child(
                    click(("reader-star", id as u64), Act::Star(id, m.star), cx)
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(34.))
                        .rounded_full()
                        .hover(move |e| e.bg(rgb(p.hover)))
                        .child(if star {
                            star_symbol(m.star, STAR_COLORS[(m.star as usize).min(11)])
                        } else {
                            icon("star", 18., p.muted).into_any_element()
                        })
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |app, _, w, cx| {
                                app.perform(Act::ShowStars(id), w, cx)
                            }),
                        ),
                );
            page = page.child(divider(p)).child(line);
            if open {
                if r.details.contains(&id) {
                    let mut info = col()
                        .flex_none()
                        .gap(px(7.))
                        .ml(px(if self.settings.split { 0. } else { 51. }))
                        .my(px(7.))
                        .p(px(13.))
                        .bg(rgb(p.subtle))
                        .rounded(px(11.));
                    let date = chrono::DateTime::from_timestamp(m.ts, 0)
                        .map(|t| {
                            t.with_timezone(&chrono::Local)
                                .format("%Y-%m-%d %H:%M:%S %:z")
                                .to_string()
                        })
                        .unwrap_or_default();
                    for (name, value) in [
                        ("发件人", m.from.as_str()),
                        (
                            "回复给",
                            m.headers.get("reply-to").map_or("", String::as_str),
                        ),
                        ("收件人", &m.to),
                        ("抄送", &m.cc),
                        ("密送", &m.bcc),
                        ("日期", &date),
                        ("主题", &m.subject),
                        ("邮件编号", &m.rfc_id),
                        ("列表", m.headers.get("list-id").map_or("", String::as_str)),
                    ] {
                        if value.is_empty() {
                            continue;
                        }
                        info = info.child(
                            row()
                                .items_start()
                                .gap(px(9.))
                                .child(text(name, 12., p.muted).w(px(63.)).flex_none())
                                .child(
                                    click(
                                        format!("detail-{id}-{name}"),
                                        Act::Copy(value.to_owned()),
                                        cx,
                                    )
                                    .tooltip(tooltip("点击复制"))
                                    .flex_1()
                                    .min_w_0()
                                    .child(text(
                                        value.to_owned(),
                                        12.5,
                                        p.ink,
                                    )),
                                ),
                        );
                    }
                    page = page.child(info);
                }
                page = page.child(self.message_body(m, id == last.id, cx).flex_none());
            } else {
                page = page.child(div().h(px(12.)).flex_none());
            }
        }
        let mut footer = row().flex_wrap().flex_none().gap(px(9.)).pt(px(15.));
        for (label, glyph, action) in [
            ("回复", "reply", Act::Reply(false, false)),
            ("回复全部", "replyall", Act::Reply(true, false)),
            ("转发", "forward", Act::Reply(false, true)),
            ("建议回复", "spark", Act::Ask(Assist::Reply)),
        ] {
            footer = footer.child(
                click(label, action, cx)
                    .flex()
                    .items_center()
                    .h(px(38.))
                    .gap(px(7.))
                    .px(px(16.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(p.border))
                    .hover(move |d| d.bg(rgb(p.hover)))
                    .child(icon(
                        glyph,
                        17.,
                        if glyph == "spark" { p.accent } else { p.muted },
                    ))
                    .child(medium(label, 13., p.ink)),
            );
        }
        col().flex_1().min_w_0().h_full().child(page.child(footer))
    }
}
