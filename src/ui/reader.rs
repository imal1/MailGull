use super::*;
use mailgull::cards::Card;

fn bytes(size: usize) -> String {
    if size >= 1 << 20 {
        format!("{:.1} MB", size as f64 / 1048576.)
    } else if size >= 1024 && size.is_multiple_of(1024) {
        format!("{} KB", size / 1024)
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
            .gap(px(6.))
            .flex_none()
            .child(icon("spark", 15., p.accent))
            .child(medium(task.title(), 13., p.ink))
            .child(text(
                if ai.loading {
                    "正在本机生成…"
                } else if ai.error {
                    "生成失败"
                } else {
                    "请核对内容"
                },
                11.,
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
            .mx(px(12.))
            .my(px(5.))
            .px(px(12.))
            .py(px(7.))
            .gap(px(4.))
            .rounded(px(10.))
            .bg(rgb(p.subtle))
            .border_1()
            .border_color(rgb(p.border))
            .child(header);
        if ai.hidden {
            return panel;
        }
        if task == Assist::Overview && !ai.question.is_empty() {
            panel = panel.child(medium(compact(&ai.question, 150), 12.5, p.ink));
        }
        let body = col()
            .id("answer-text")
            .max_h(px(if task.edits() { 112. } else { 160. }))
            .overflow_y_scroll()
            .text_size(px(13.5))
            .line_height(px(21.))
            .text_color(rgb(if ai.error { p.bad } else { p.ink }));
        if task == Assist::Reply && !ai.error {
            for (i, reply) in ai.replies.iter().enumerate() {
                panel = panel.child(
                    click(("suggestion", i), Act::PickReply(i), cx)
                        .flex()
                        .items_center()
                        .p(px(8.))
                        .gap(px(7.))
                        .rounded(px(8.))
                        .bg(rgb(p.sheet))
                        .hover(move |d| d.bg(rgb(p.hover)))
                        .child(text(reply.clone(), 12.5, p.ink).flex_1())
                        .child(icon("reply", 14., p.blue)),
                );
            }
        } else if !ai.output.is_empty()
            && !(task == Assist::Inbox && !ai.error)
            && !(task == Assist::Complete && self.editors["body"].read(cx).suggesting())
        {
            panel = panel.child(body.child(ai.output.clone()));
        }
        if !ai.cards.is_empty() && !ai.loading && !ai.error {
            let mut actions = row().flex_wrap().gap(px(6.));
            for (i, c) in ai.cards.iter().enumerate() {
                actions = actions.child(
                    click(("card-accept", i), Act::AcceptCard(i), cx)
                        .px(px(9.))
                        .py(px(4.))
                        .rounded(px(12.))
                        .bg(rgb(p.selected))
                        .child(medium(
                            format!("保存第 {} 张{}卡片", i + 1, c.kind),
                            11.5,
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
        let symbol = match card.kind.as_str() {
            "航班" => "plane",
            "住宿" => "home",
            "订单" | "包裹" | "配送" => "brief",
            "账单" => "draft",
            "票务" => "ticket",
            "活动" => "clock",
            _ => "tag",
        };
        let mut head = row()
            .gap(px(7.))
            .child(
                row()
                    .flex_none()
                    .gap(px(5.))
                    .h(px(24.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .bg(rgb(p.chip))
                    .child(icon(symbol, 14., p.on_chip))
                    .child(medium(card.kind.clone(), 12., p.on_chip)),
            )
            .child(medium(card.title.clone(), 14., p.ink).truncate().min_w_0())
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
                .child(text("最新原件", 11.5, p.blue)),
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
                .gap(px(4.))
                .rounded_full()
                .px(px(6.))
                .py(px(3.))
                .hover(move |d| d.bg(rgb(p.hover)))
                .child(icon("clock", 13.5, p.blue))
                .child(text(if set { "取消提醒" } else { "提醒我" }, 11.5, p.blue)),
            );
        }
        let mut fields = row().flex_wrap().gap(px(10.));
        for (label, value) in &card.lines {
            let value = chrono::DateTime::parse_from_rfc3339(value)
                .map(|dt| dt.format("%-m月%-d日 %H:%M %:z").to_string())
                .unwrap_or_else(|_| value.clone());
            fields = fields.child(
                col()
                    .min_w(px(108.))
                    .max_w(px(320.))
                    .pr(px(10.))
                    .gap(px(2.))
                    .child(text(label.clone(), 11.5, p.muted))
                    .child(medium(value, 13., p.ink)),
            );
        }
        col()
            .w_full()
            .mt(px(10.))
            .p(px(12.))
            .gap(px(10.))
            .rounded(px(10.))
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
            .max_w(px(620.))
            .my(px(8.))
            .gap(px(8.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(p.border))
            .p(px(12.))
            .child(
                row()
                    .gap(px(8.))
                    .child(icon("local", 14.5, p.blue))
                    .child(medium("动态邮件", 13.5, p.ink))
                    .child(badge("仅在本机交互", p.positive, p.chip)),
            );
        if let Some(slide) = form.slides.get(form.slide) {
            card = card.child(
                row()
                    .gap(px(8.))
                    .bg(rgb(p.subtle))
                    .rounded(px(8.))
                    .p(px(6.))
                    .child(tool("slide-prev", "back", Act::AmpSlide(false), p, cx))
                    .child(text(slide.clone(), 12.5, p.ink).flex_1().min_w_0())
                    .child(text(
                        format!("{} / {}", form.slide + 1, form.slides.len()),
                        11.5,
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
                    .rounded(px(7.))
                    .bg(rgb(p.subtle))
                    .px(px(9.))
                    .py(px(6.))
                    .child(medium(title.clone(), 12.5, p.ink))
                    .child(icon(if open { "up" } else { "chev" }, 13., p.muted)),
            );
            if open {
                card = card.child(text(detail.clone(), 12.5, p.muted).px(px(8.)));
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
                    .gap(px(7.))
                    .py(px(2.))
                    .child(icon(
                        if f.value.is_empty() { "box" } else { "checked" },
                        15.,
                        p.blue,
                    ))
                    .child(text(label, 12.5, p.ink))
                    .into_any_element(),
                "select" | "radio" => click(("amp-value", i), Act::AmpSelect(i), cx)
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(30.))
                    .child(text(label, 12.5, p.ink))
                    .child(
                        row()
                            .rounded(px(6.))
                            .px(px(8.))
                            .py(px(4.))
                            .gap(px(10.))
                            .bg(rgb(p.chip))
                            .child(medium(
                                if f.value.is_empty() {
                                    "选择一项".to_string()
                                } else {
                                    f.value.clone()
                                },
                                12.,
                                p.blue,
                            ))
                            .child(icon("chev", 13., p.blue)),
                    )
                    .into_any_element(),
                _ => row()
                    .gap(px(8.))
                    .child(text(label, 12.5, p.ink).min_w(px(78.)))
                    .child(self.input(&key, if f.kind == "textarea" { 72. } else { 32. }))
                    .into_any_element(),
            });
        }
        if !form.fields.is_empty() {
            card = card.child(
                row()
                    .child(primary("本地校验", Act::AmpCheck, p, cx))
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
    pub(super) fn ensure_web(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.web.is_some() {
            return;
        }
        let Ok((host, rx)) = native::ThreadWebView::create(self.web_db_path.clone()) else {
            return;
        };
        let Ok(view) = (unsafe { NativeView::new(host.view_ptr(), window, cx) }) else {
            return;
        };
        view.reserve_action::<crate::Quit>();
        view.reserve_action::<crate::NewMail>();
        view.reserve_action::<crate::Search>();
        let p = self.palette();
        view.set_background(rgb(p.sheet), cx);
        self.web = Some(WebThread {
            host,
            view,
            remote_token: unique(),
            last_digest: 0,
            gutter: 0.,
            dark: self.settings.dark,
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(ev) = rx.recv().await {
                if this
                    .update_in(cx, |app, window, cx| {
                        app.dispatch_web_action(ev, window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn dispatch_web_action(
        &mut self,
        ev: native::WebAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let act = match ev.action.as_str() {
            "reader-gutter" => {
                if let Some(web) = &mut self.web {
                    let gutter = ev.msg_id.clamp(0, 24) as f32;
                    if web.gutter != gutter {
                        web.gutter = gutter;
                        cx.notify();
                    }
                }
                return;
            }
            "toggle-msg" => Act::ToggleMsg(ev.msg_id),
            "details" => Act::Details(ev.msg_id),
            "star" => Act::Star(ev.msg_id, ev.extra.parse().unwrap_or(0)),
            "show-stars" => Act::ShowStars(ev.msg_id),
            "copy" => Act::Copy(ev.extra),
            "copy-body" => Act::CopyBody(ev.msg_id),
            "toggle-translation" => Act::ToggleTranslation,
            "load-remote" => Act::RemoteImages(ev.msg_id, true),
            "hide-remote" => Act::RemoteImages(ev.msg_id, false),
            "trust-sender" => Act::TrustSender(ev.extra),
            "toggle-plain" => Act::TogglePlain(ev.msg_id),
            "quote" => Act::Quote(ev.msg_id),
            "read-html" => Act::ReadHtml(ev.msg_id),
            "edit-draft" => Act::EditGmail(ev.msg_id),
            "reply-msg" => Act::ReplyMessage(ev.msg_id, false, false),
            "reply-all-msg" => Act::ReplyMessage(ev.msg_id, true, false),
            "forward-msg" => Act::ReplyMessage(ev.msg_id, false, true),
            "ask-summary" => Act::AskMessage(Assist::Summary, ev.msg_id),
            "ask-translate" => Act::AskMessage(Assist::Translate, ev.msg_id),
            "unsubscribe" => Act::ManageSubscription(ev.msg_id),
            "file-preview" => Act::File(ev.msg_id, ev.extra.parse().unwrap_or(0), false),
            "file-save" => Act::File(ev.msg_id, ev.extra.parse().unwrap_or(0), true),
            "more-files" => Act::MoreFiles,
            "reply" => Act::Reply(false, false),
            "reply-all" => Act::Reply(true, false),
            "forward" => Act::Reply(false, true),
            "suggest-reply" => Act::Ask(Assist::Reply),
            _ => return,
        };
        self.perform(act, window, cx);
    }

    pub(super) fn sync_web(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.screen != Screen::Mail || !self.reading() || self.reader.messages.is_empty() {
            return;
        }
        self.ensure_web(window, cx);
        let (last_digest, token) = {
            let Some(web) = self.web.as_mut() else {
                return;
            };
            if web.dark != self.settings.dark {
                web.dark = self.settings.dark;
                let p = Palette::new(self.settings.dark);
                web.view.set_background(rgb(p.sheet), cx);
            }
            (web.last_digest, web.remote_token.clone())
        };
        let digest = self.web_thread_digest();
        if digest == last_digest {
            return;
        }
        let (payload, msg_ids) = self.build_thread_payload(&token);
        if let Some(web) = self.web.as_mut() {
            web.host.update(&payload, &token, &msg_ids);
            web.last_digest = digest;
        }
    }

    fn is_remote_allowed(&self, m: &Message) -> bool {
        if self.reader.allow_remote.contains(&m.id) {
            return true;
        }
        if self.reader.block_remote.contains(&m.id) {
            return false;
        }
        if !self.settings.block_remote_images {
            return true;
        }
        let from = email(&m.from);
        !from.is_empty()
            && self
                .settings
                .trusted_senders
                .iter()
                .any(|s| s.eq_ignore_ascii_case(from))
    }

    fn web_thread_digest(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.reader.tid.hash(&mut h);
        self.settings.dark.hash(&mut h);
        self.settings.split.hash(&mut h);
        self.narrow.hash(&mut h);
        self.show_files.hash(&mut h);
        self.settings.block_remote_images.hash(&mut h);
        self.settings.trusted_senders.hash(&mut h);
        self.page.highlights.hash(&mut h);
        let tr_active = self.ai.action == Some(Assist::Translate)
            && !self.ai.error
            && !self.ai.loading
            && !self.ai.hidden;
        tr_active.hash(&mut h);
        if tr_active {
            self.ai.sources.hash(&mut h);
        }
        for m in &self.reader.messages {
            self.message_version(m, tr_active).hash(&mut h);
        }
        h.finish()
    }

    fn message_version(&self, m: &Message, tr_active: bool) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        m.id.hash(&mut h);
        m.ts.hash(&mut h);
        m.star.hash(&mut h);
        m.has(STAR).hash(&mut h);
        m.has(DRAFT).hash(&mut h);
        m.text.len().hash(&mut h);
        m.html.len().hash(&mut h);
        m.parts.len().hash(&mut h);
        self.reader.expanded.contains(&m.id).hash(&mut h);
        self.reader.details.contains(&m.id).hash(&mut h);
        self.reader.quotes.contains(&m.id).hash(&mut h);
        self.reader.plain_mode.contains(&m.id).hash(&mut h);
        self.is_remote_allowed(m).hash(&mut h);
        (tr_active && self.ai.sources.contains(&m.id)).hash(&mut h);
        self.settings.dark.hash(&mut h);
        self.settings.split.hash(&mut h);
        self.show_files.hash(&mut h);
        self.page.highlights.hash(&mut h);
        self.reader.messages.len().hash(&mut h);
        h.finish()
    }

    fn build_thread_payload(&self, remote_token: &str) -> (String, Vec<i64>) {
        let r = &self.reader;
        let multi = r.messages.len() > 1;
        let tr_active = self.ai.action == Some(Assist::Translate)
            && !self.ai.error
            && !self.ai.loading
            && !self.ai.hidden;
        let empty_cids = BTreeMap::new();
        let mut msg_ids = Vec::with_capacity(r.messages.len());
        let mut items = Vec::with_capacity(r.messages.len());
        for m in &r.messages {
            msg_ids.push(m.id);
            let open = r.expanded.contains(&m.id);
            let translated = tr_active && self.ai.sources.contains(&m.id);
            let force_plain = r.plain_mode.contains(&m.id);
            let remote_allowed = self.is_remote_allowed(m);
            let from_name = display_name(&m.from);
            let from_email = email(&m.from);
            let av_ch = from_name.chars().next().unwrap_or('M');
            let av_color = format!("#{:06x}", self.sender_color(from_name));
            let subtitle = if open {
                format!(
                    "发送至 {}{}{}",
                    if !m.to.contains([',', ';'])
                        && email(&m.to).eq_ignore_ascii_case(self.account())
                    {
                        "我"
                    } else {
                        &m.to
                    },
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
                compact(&markup::clean_plain(&m.text, &m.html), 110)
            };
            let draft_label = if open && m.has(DRAFT) {
                if m.uid.starts_with("local:") {
                    "本地草稿"
                } else if self.gmail() {
                    "Gmail 草稿"
                } else {
                    "服务器草稿"
                }
            } else {
                ""
            };
            let details: Vec<(&str, String)> = if open && r.details.contains(&m.id) {
                let date = chrono::DateTime::from_timestamp(m.ts, 0)
                    .map(|t| {
                        t.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M:%S %:z")
                            .to_string()
                    })
                    .unwrap_or_default();
                [
                    ("发件人", m.from.as_str()),
                    (
                        "回复给",
                        m.headers.get("reply-to").map_or("", String::as_str),
                    ),
                    ("收件人", m.to.as_str()),
                    ("抄送", m.cc.as_str()),
                    ("密送", m.bcc.as_str()),
                    ("日期", date.as_str()),
                    ("主题", m.subject.as_str()),
                    ("邮件编号", m.rfc_id.as_str()),
                    ("列表", m.headers.get("list-id").map_or("", String::as_str)),
                ]
                .into_iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(k, v)| (k, v.to_owned()))
                .collect()
            } else {
                Vec::new()
            };

            let mut body_html = String::new();
            let mut plain_html = String::new();
            let mut quote_html = String::new();
            let mut blocked_remote = 0usize;
            let mut has_remote = false;
            if open && !translated {
                if !m.html.is_empty() && !force_plain {
                    let known: BTreeSet<String> = m
                        .parts
                        .iter()
                        .filter(|p| {
                            !p.cid.is_empty()
                                && matches!(
                                    p.mime.as_str(),
                                    "image/png"
                                        | "image/jpeg"
                                        | "image/gif"
                                        | "image/webp"
                                        | "image/bmp"
                                        | "image/x-icon"
                                        | "image/avif"
                                )
                        })
                        .map(|p| p.cid.clone())
                        .collect();
                    let rendered = markup::render_shadow_fragment(
                        &m.html,
                        &markup::RenderOptions {
                            msg_id: m.id,
                            cid_data: &empty_cids,
                            cid_known: Some(&known),
                            allow_remote_images: remote_allowed,
                            remote_token,
                            dark: self.settings.dark,
                            shadow: true,
                        },
                    );
                    body_html = rendered.html;
                    blocked_remote = rendered.blocked_remote_images;
                    has_remote = rendered.has_remote_images;
                } else {
                    let cleaned = markup::clean_plain(&m.text, &m.html);
                    let (body, quote) = mime::split_quote(&cleaned);
                    plain_html = plain_to_html(body.trim_end(), &self.page.highlights);
                    if !quote.is_empty() {
                        quote_html = plain_to_html(quote, &self.page.highlights);
                    }
                }
            }

            let files: Vec<serde_json::Value> = if open && !m.parts.is_empty() {
                m.parts
                    .iter()
                    .enumerate()
                    .take(if self.show_files { usize::MAX } else { 6 })
                    .map(|(slot, f)| {
                        serde_json::json!({
                            "slot": slot,
                            "name": f.name,
                            "size": bytes(f.size),
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let star_color = format!("#{:06x}", STAR_COLORS[(m.star as usize).min(11)]);
            let star_glyph = if m.star < 6 {
                "★"
            } else {
                ["!", "»", "!", "✓", "i", "?"]
                    .get(m.star as usize - 6)
                    .copied()
                    .unwrap_or("★")
            };
            items.push(serde_json::json!({
                "id": m.id,
                "ver": format!("{:x}", self.message_version(m, tr_active)),
                "open": open,
                "fromName": from_name,
                "fromEmail": from_email,
                "avatarChar": av_ch.to_uppercase().to_string(),
                "avatarColor": av_color,
                "avatarGlyph": sender_glyph(from_name),
                "subtitle": subtitle,
                "draftLabel": draft_label,
                "time": time_label(m.ts, true).trim_start_matches(&chrono::Local::now().format("%Y年").to_string()),
                "starred": m.has(STAR),
                "star": m.star,
                "starColor": star_color,
                "starGlyph": star_glyph,
                "details": details,
                "translated": translated,
                "hasHtml": !m.html.is_empty(),
                "forcePlain": force_plain,
                "bodyHtml": body_html,
                "plainHtml": plain_html,
                "quoteHtml": quote_html,
                "quoteOpen": r.quotes.contains(&m.id),
                "blockedRemote": blocked_remote,
                "hasRemote": has_remote,
                "remoteAllowed": remote_allowed,
                "blockByDefault": self.settings.block_remote_images,
                "isDraft": m.has(DRAFT),
                "editDraftLabel": if self.settings.mail.is_some() { "编辑本机副本" } else { "继续编辑草稿" },
                "multi": multi,
                "canUnsub": m.headers.contains_key("list-unsubscribe"),
                "files": files,
                "totalFiles": m.parts.len(),
                "hasMoreFiles": m.parts.len() > 6,
                "showFiles": self.show_files,
            }));
        }

        let payload = serde_json::json!({
            "tid": r.tid,
            "dark": self.settings.dark,
            "split": self.settings.split,
            "narrow": self.narrow && self.settings.split,
            "messages": items,
        })
        .to_string();
        (payload, msg_ids)
    }

    pub(super) fn reader_view(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let r = &self.reader;
        let Some(last) = r.messages.last() else {
            return col().flex_1().child(text("该会话已被移除", 14., p.muted));
        };
        let split = self.settings.split;
        // A native view starts at integral points. Preserve the subpixel
        // remainder inside WebKit, so its message and the GPUI header use
        // the same column, including the actual scrollbar gutter.
        let viewport = self.layout.reader_width(split);
        let gutter = self.web.as_ref().map_or(0., |web| web.gutter);
        let width = viewport - gutter;
        let pad = if width <= 530. {
            14.
        } else {
            (self.layout.width * 0.018).clamp(14., 24.).round()
        };
        let gap = if width <= 530. { 8. } else { 10. };
        let title_size = (width * 0.024).clamp(16., 20.).round();
        let offset = viewport.round() - viewport;
        let inset = pad + ((width - 960.).max(0.) * 0.5).floor();
        if let Some(web) = &self.web {
            web.host.layout(offset, pad, 0., self.layout.inner_radius());
        }
        let title = r.messages.first().map_or("", |m| m.subject.as_str());
        let id = last.id;
        let starred = last.has(STAR);
        let head = row()
            .gap(px(8.))
            .flex_none()
            .mb(px(gap))
            .child(
                medium(
                    if title.is_empty() {
                        "（无主题）"
                    } else {
                        title
                    }
                    .to_owned(),
                    title_size,
                    p.ink,
                )
                .text_color(tint(p.ink, 0.95))
                .line_height(px((title_size * 1.35).round()))
                .flex_1()
                .min_w_0(),
            )
            .child(
                click(
                    "reader-star",
                    Act::Star(id, if starred { last.star } else { 0 }),
                    cx,
                )
                .flex()
                .items_center()
                .justify_center()
                .flex_none()
                .size(px(28.))
                .rounded_full()
                .tooltip(tooltip("星标 · 右键更换样式"))
                .aria_label("星标")
                .aria_selected(starred)
                .hover(move |d| d.bg(tint(p.warm, 0.12)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, w, cx| this.perform(Act::ShowStars(id), w, cx)),
                )
                .child(if starred {
                    star_symbol(last.star, STAR_COLORS[(last.star as usize).min(11)])
                } else {
                    icon("star", 16., p.outline).into_any_element()
                }),
            );
        let mut tools = row().flex_wrap().gap(px(6.)).flex_none();
        if last.has(INBOX) && self.folder != "in:inbox" {
            tools = tools.child(badge("收件箱", p.on_chip, p.chip));
        }
        for (uid, label) in &self.folders {
            if r.messages.iter().any(|m| m.labels.contains(uid)) {
                let name = label.rsplit('/').next().unwrap_or(label).trim();
                tools = tools.child(label_tag(
                    name,
                    self.folder_colors.get(uid).copied().unwrap_or(p.blue),
                    p,
                ));
            }
        }
        if let Some(v) = last.snooze.checked_sub(now()).filter(|v| *v > 0) {
            tools = tools.child(text(
                format!("{} 提醒", time_label(now() + v, true)),
                11.5,
                p.muted,
            ));
        }
        tools = tools.child(spacer());
        for (name, task) in [
            ("会话摘要", Assist::Summary),
            ("翻译", Assist::Translate),
            ("提取卡片", Assist::Card),
        ] {
            tools = tools.child(
                click(name, Act::Ask(task), cx)
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .h(px(26.))
                    .px(px(9.))
                    .rounded(px(7.))
                    .bg(rgb(p.chip))
                    .hover(move |d| d.bg(rgb(p.selected)))
                    .when(task == Assist::Summary, |d| {
                        d.child(icon("spark", 13.5, p.on_chip))
                    })
                    .child(text(name, 12., p.on_chip).font_weight(FontWeight::MEDIUM)),
            );
        }
        let mut header = col()
            .id(("reader-top", r.tid as u64))
            .w_full()
            .flex_none()
            .max_h(px(300.))
            .overflow_y_scroll()
            .pl(px((offset + inset).round()))
            .pr(px((gutter + inset).round()))
            .pt(px(pad))
            .pb(px(gap))
            .child(head)
            .child(tools);
        if self.ai.action.is_some_and(|t| !t.edits()) {
            header = header.child(self.answer(cx));
        }
        let mut cards = BTreeSet::new();
        for c in r.messages.iter().rev().flat_map(|m| &m.cards) {
            if cards.insert(&c.key) {
                header = header.child(self.structured_card(c, cx).flex_none());
            }
        }
        if !last.amp.is_empty() && r.expanded.contains(&last.id) {
            header = header.child(self.amp(cx).flex_none());
        }

        let body = if let Some(web) = &self.web {
            div().flex_1().min_h_0().w_full().child(web.view.clone())
        } else {
            div().flex_1().min_h_0().w_full()
        };
        col()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .bg(tint(p.sheet, 0.82 * 0.98))
            .child(header)
            .child(body)
    }
}

fn plain_to_html(value: &str, terms: &[String]) -> String {
    if value.is_empty() {
        return String::new();
    }
    let hay = value.to_ascii_lowercase();
    let mut hits: Vec<std::ops::Range<usize>> = Vec::new();
    for term in terms.iter().filter(|t| !t.is_empty()).take(32) {
        for (i, found) in hay.match_indices(&term.to_ascii_lowercase()).take(32) {
            let r = i..i + found.len();
            if !hits
                .iter()
                .any(|old| old.start < r.end && old.end > r.start)
            {
                hits.push(r);
            }
        }
    }
    hits.sort_by_key(|r| r.start);
    let mut out = String::with_capacity(value.len() + 64);
    let mut pos = 0;
    for r in hits {
        if r.start > pos {
            out.push_str(&markup::escape(&value[pos..r.start]));
        }
        out.push_str("<mark>");
        out.push_str(&markup::escape(&value[r.clone()]));
        out.push_str("</mark>");
        pos = r.end;
    }
    if pos < value.len() {
        out.push_str(&markup::escape(&value[pos..]));
    }
    out
}
