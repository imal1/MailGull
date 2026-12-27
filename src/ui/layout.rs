use super::*;

impl Mailbox {
    fn top(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let focused = self.editors["q"].read(cx).focus.is_focused(w);
        let field = self.editors["q"].clone();
        let search = row()
            .w_full()
            .max_w(px(756.))
            .min_w(px(300.))
            .h(px(46.))
            .px(px(8.))
            .rounded(px(24.))
            .bg(rgb(if focused { p.sheet } else { p.field }))
            .when(focused, |d| d.shadow_sm())
            .child(tool("go", "search", Act::Search, p, cx))
            .child(
                div()
                    .flex_1()
                    .h(px(36.))
                    .mx(px(6.))
                    .capture_any_mouse_down(cx.listener(|app, e: &MouseDownEvent, _, cx| {
                        // A second click in an already focused field does not fire on_focus.
                        if e.button == MouseButton::Left {
                            app.hints = true;
                            app.hint_idx = None;
                            cx.notify();
                        }
                    }))
                    .child(field),
            )
            .when(!self.query.is_empty(), |d| {
                d.child(tool("clear", "close", Act::Clear, p, cx))
            })
            .child(tool(
                "advanced",
                "tune",
                Act::Toggle(Popup::Advanced),
                p,
                cx,
            ));
        let mut top = row()
            .h(px(72.))
            .flex_none()
            .pl(px(15.))
            .pr(px(19.))
            .gap(px(10.));
        top = top.child(
            row()
                .w(px(if self.collapsed { 72. } else { 203. }))
                .gap(px(8.))
                .flex_none()
                .child(tool("menu", "menu", Act::Collapse, p, cx))
                .when(!self.collapsed, |d| {
                    d.child(
                        row()
                            .size(px(33.))
                            .rounded(px(10.))
                            .bg(rgb(0x216dd1))
                            .justify_center()
                            .child(icon("logo", 25., 0xffffff)),
                    )
                    .child(medium("MailGull", 21., p.ink))
                }),
        );
        top.child(search)
            .child(spacer())
            .child(
                button("智能搜信", Act::Ask(Assist::Interpret), p, cx)
                    .bg(rgb(p.chip))
                    .text_color(rgb(p.accent)),
            )
            .child(tool("help", "updates", Act::Toggle(Popup::Help), p, cx))
            .child(tool(
                "settings",
                "settings",
                Act::Screen(Screen::Settings),
                p,
                cx,
            ))
            .child(
                click("profile", Act::Toggle(Popup::Accounts), cx)
                    .tooltip(tooltip("切换或添加账号"))
                    .child(avatar(
                        if self.account() == LOCAL {
                            "M"
                        } else {
                            self.account()
                        },
                        35.,
                    )),
            )
    }
    fn sidebar_row(
        &self,
        (name, key): (&str, &str),
        glyph: &'static str,
        active: bool,
        count: usize,
        a: Act,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette();
        let fg = if active { p.blue } else { p.ink };
        click(format!("nav-{key}"), a, cx)
            .when(self.collapsed, |d| d.tooltip(tooltip(name)))
            .flex()
            .flex_none()
            .items_center()
            .h(px(35.))
            .pl(px(15.))
            .pr(px(16.))
            .gap(px(15.))
            .rounded(px(18.))
            .when(active, |d| d.bg(rgb(p.selected)))
            .when(!active, |d| d.hover(move |d| d.bg(rgb(p.hover))))
            .child(icon(glyph, 18., if active { fg } else { p.muted }))
            .when(!self.collapsed, |d| {
                d.child(
                    text(name.to_owned(), 13.5, fg)
                        .flex_1()
                        .truncate()
                        .when(count > 0 || active, |e| e.font_weight(FontWeight::SEMIBOLD)),
                )
                .when(count > 0, |e| {
                    e.child(medium(
                        if count > 9999 {
                            "9999+".to_string()
                        } else {
                            count.to_string()
                        },
                        12.,
                        fg,
                    ))
                })
            })
    }
    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let collapsed = self.collapsed;
        let mut nav = col()
            .w(px(if collapsed { 81. } else { 226. }))
            .h_full()
            .flex_none()
            .px(px(12.))
            .pb(px(13.))
            .gap(px(2.));
        nav = nav.child(
            row().h(px(68.)).flex_none().pl(px(3.)).child(
                click("compose", Act::Compose, cx)
                    .tooltip(tooltip("写邮件 · ⌘N"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(53.))
                    .px(px(if collapsed { 14. } else { 22. }))
                    .gap(px(14.))
                    .rounded(px(17.))
                    .bg(rgb(p.compose))
                    .hover(|d| d.shadow_md())
                    .child(icon("write", 21., p.ink))
                    .when(!collapsed, |d| d.child(medium("写邮件", 14., p.ink))),
            ),
        );
        let mut list = col()
            .id("navigation")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(1.));
        for (name, key, glyph, count) in [
            ("收件箱", "in:inbox", "inbox", self.unread),
            ("已加星标", "is:starred", "star", 0),
            ("稍后提醒", "in:snoozed", "clock", 0),
            ("已发送", "in:sent", "sent", 0),
            ("草稿", "draft", "draft", self.drafts.len()),
            (
                "发件箱",
                "queue",
                "alerts",
                self.queue.len() + self.sync_issues.len(),
            ),
            ("AI Inbox", "ai", "spark", 0),
        ] {
            let (a, selected) = match key {
                "draft" => (Act::Screen(Screen::Drafts), self.screen == Screen::Drafts),
                "queue" => (Act::Screen(Screen::Queue), self.screen == Screen::Queue),
                "ai" => (Act::Screen(Screen::InboxAI), self.screen == Screen::InboxAI),
                _ => (
                    Act::Nav(key.into()),
                    self.screen == Screen::Mail && self.query.is_empty() && self.folder == key,
                ),
            };
            list = list.child(self.sidebar_row((name, key), glyph, selected, count, a, cx));
        }
        list = list.child(self.sidebar_row(
            (if self.more { "收起" } else { "更多" }, "more"),
            if self.more { "up" } else { "chev" },
            false,
            0,
            Act::ToggleMore,
            cx,
        ));
        if self.more {
            list = list.child(self.sidebar_row(
                ("订阅管理", "subscriptions"),
                "mail",
                self.screen == Screen::Subscriptions,
                0,
                Act::Screen(Screen::Subscriptions),
                cx,
            ));
            for (name, key, glyph) in [
                ("重要邮件", "is:important", "important"),
                ("所有邮件", "in:all", "mailbox"),
                ("已归档", "in:archive", "archive"),
                ("已忽略", "is:muted", "mute"),
                ("垃圾邮件", "in:spam", "spam"),
                ("回收站", "in:trash", "trash"),
                (
                    if self.gmail() {
                        "Gmail 草稿"
                    } else {
                        "服务器草稿"
                    },
                    "in:draft",
                    "draft",
                ),
            ] {
                if key == "in:draft" && !self.remote_flags() {
                    continue;
                }
                list = list.child(self.sidebar_row(
                    (name, key),
                    glyph,
                    self.screen == Screen::Mail && self.folder == key,
                    0,
                    Act::Nav(key.into()),
                    cx,
                ));
            }
        }
        if !collapsed {
            list = list.child(
                row()
                    .mt(px(16.))
                    .mb(px(4.))
                    .pl(px(16.))
                    .pr(px(5.))
                    .justify_between()
                    .child(medium("标签", 15., p.ink))
                    .child(tool(
                        "addlabel",
                        "plus",
                        Act::Toggle(Popup::LabelEdit),
                        p,
                        cx,
                    )),
            );
            for (uid, name) in &self.folders {
                let q = format!("label:\"{}\"", uid.replace('"', ""));
                let color = self.folder_colors.get(uid).copied().unwrap_or(p.muted);
                let nested = name
                    .rsplit_once('/')
                    .is_some_and(|(parent, _)| self.folder_names.contains(parent.trim()));
                let label = if nested {
                    name.rsplit('/').next().unwrap_or(name).trim()
                } else {
                    name
                }
                .to_string();
                list = list.child(
                    click(format!("nav-{uid}"), Act::Nav(q.clone()), cx)
                        .group("label-row")
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener({
                                let uid = uid.clone();
                                move |this, _, w, cx| {
                                    this.perform(Act::EditLabel(uid.clone()), w, cx)
                                }
                            }),
                        )
                        .flex()
                        .items_center()
                        .gap(px(11.))
                        .pl(px(16.
                            + if nested {
                                12. * name.matches('/').count().min(3) as f32
                            } else {
                                0.
                            }))
                        .h(px(34.))
                        .rounded(px(18.))
                        .flex_none()
                        .when(self.folder == q, |d| d.bg(rgb(p.selected)))
                        .hover(move |d| d.bg(rgb(p.hover)))
                        .child(icon(
                            if uid.starts_with("imap-folder:") {
                                "folder"
                            } else {
                                "tag"
                            },
                            17.,
                            color,
                        ))
                        .child(text(label, 13., p.ink).flex_1().truncate())
                        .when(!uid.starts_with("imap-folder:"), |d| {
                            d.child(
                                tool(
                                    format!("label-menu-{uid}"),
                                    "more",
                                    Act::EditLabel(uid.clone()),
                                    p,
                                    cx,
                                )
                                .size(px(29.))
                                .invisible()
                                .group_hover("label-row", |s| s.visible()),
                            )
                        }),
                );
            }
            if self.folders.is_empty() {
                list = list.child(text("点 + 创建标签", 12., p.faint).pl(px(16.)));
            }
        }
        nav.child(list).child(
            row()
                .mt(px(8.))
                .pl(px(14.))
                .gap(px(9.))
                .flex_none()
                .child(icon(
                    if self.remote() { "sync" } else { "local" },
                    16.,
                    p.muted,
                ))
                .when(!collapsed, |d| {
                    d.child(
                        text(
                            if self.status.is_empty() {
                                match self.account() {
                                    DEMO => "演示邮箱 · 仅本机",
                                    LOCAL => "本地邮箱",
                                    _ if self.gmail() => "正在连接 Gmail",
                                    _ if self.remote_flags() => "正在连接 IMAP",
                                    _ => "正在连接 POP3",
                                }
                            } else {
                                &self.status
                            }
                            .to_owned(),
                            11.5,
                            p.muted,
                        )
                        .truncate(),
                    )
                }),
        )
    }
    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let reading = self.reading();
        let selected = !self.selection.is_empty();
        let mut bar = row().flex_none().h(px(51.)).px(px(13.)).gap(px(3.));
        if reading {
            bar = bar
                .child(tool("back", "back", Act::Back, p, cx))
                .child(sep(p));
        } else {
            bar = bar.child(tool(
                "toggle-all",
                if selected { "checked" } else { "box" },
                Act::ToggleAll,
                p,
                cx,
            ));
        }
        if reading || selected {
            if selected {
                bar = bar.child(medium(format!("{} 项", self.selection.len()), 12., p.blue));
            }
            let restore = matches!(
                self.folder.as_str(),
                "in:trash" | "in:spam" | "in:archive" | "in:snoozed" | "is:muted"
            );
            bar = bar
                .child(tool(
                    "archive",
                    if restore { "inbox" } else { "archive" },
                    Act::Mark(if restore { "inbox" } else { "archive" }.into()),
                    p,
                    cx,
                ))
                .child(tool("spam", "spam", Act::Mark("spam".into()), p, cx))
                .child(tool("trash", "trash", Act::Mark("trash".into()), p, cx))
                .child(sep(p))
                .child(tool(
                    "read",
                    if reading { "mail" } else { "read" },
                    Act::Mark(if reading { "unread" } else { "read" }.into()),
                    p,
                    cx,
                ))
                .child(tool("snooze", "clock", Act::Toggle(Popup::Snooze), p, cx))
                .child(tool(
                    "apply-label",
                    "tag",
                    Act::Toggle(Popup::ApplyLabel),
                    p,
                    cx,
                ));
        } else {
            bar = bar.child(tool("refresh", "sync", Act::Refresh, p, cx));
        }
        bar = bar
            .child(tool("more", "more", Act::Toggle(Popup::More), p, cx))
            .child(spacer());
        if self.searching && !self.narrow {
            bar = bar.child(text("检索中…", 12., p.muted));
        }
        if !self.query.is_empty() && !reading && !(selected && self.narrow) {
            bar = bar.child(button(
                if self.sort == Sort::Recent {
                    "按时间排序"
                } else {
                    "最相关"
                },
                Act::Sort,
                p,
                cx,
            ));
        }
        let page = if self.page.total == 0 {
            "0 封".into()
        } else if reading {
            let index = self
                .page
                .rows
                .iter()
                .position(|r| r.tid == self.reader.tid)
                .map(|i| (i + self.page.offset + 1).to_string())
                .unwrap_or("—".into());
            format!("{index} / {}", self.page.total)
        } else if self.narrow {
            format!(
                "{}–{} / {}",
                self.page.offset + 1,
                self.page.offset + self.page.rows.len(),
                self.page.total
            )
        } else {
            format!(
                "{}–{}  共 {} 个会话",
                self.page.offset + 1,
                self.page.offset + self.page.rows.len(),
                self.page.total
            )
        };
        bar.child(text(page, 12., p.muted).mr(px(7.)))
            .child(tool("prev", "left", Act::Page(false), p, cx))
            .child(tool("next", "right", Act::Page(true), p, cx))
            .child(sep(p))
            .child(tool("layout", "panel", Act::ToggleSplit, p, cx))
    }
    fn tabs(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let mut tabs = row()
            .h(px(53.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(p.border));
        for (i, (name, glyph)) in [
            ("主要", "inbox"),
            ("社交", "social"),
            ("推广", "promo"),
            ("更新", "updates"),
            ("论坛", "forums"),
        ]
        .iter()
        .enumerate()
        {
            let active = i == self.category;
            let c = if active { p.blue } else { p.muted };
            let count = self.counts[i];
            tabs = tabs.child(
                click(("category", i), Act::Tab(i), cx)
                    .flex()
                    .items_center()
                    .pl(px(if self.narrow { 12. } else { 21. }))
                    .gap(px(12.))
                    .h_full()
                    .flex_1()
                    .max_w(px(225.))
                    .hover(move |d| d.bg(rgb(p.subtle)))
                    .when(active, |d| d.border_b_2().border_color(rgb(c)))
                    .child(icon(glyph, 18., c))
                    .child(medium(*name, 13.5, c))
                    .when(!self.narrow && count > 0 && i != 0, |d| {
                        d.child(badge(format!("{count} 新"), p.positive, p.chip))
                    }),
            );
        }
        tabs
    }
    fn chips(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let mut bar = row()
            .h(px(50.))
            .px(px(20.))
            .gap(px(8.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(p.border));
        let filters = query::forms::active_filters(&self.query);
        for (title, filter) in [
            ("有附件", "has:attachment"),
            ("未读", "is:unread"),
            ("最近 7 天", "newer_than:7d"),
            ("发给我", "to:me"),
        ] {
            let active = filters.iter().any(|s| s == filter);
            bar = bar.child(
                button(title, Act::Chip(filter.into()), p, cx)
                    .border_1()
                    .border_color(rgb(p.border))
                    .when(active, |d| d.bg(rgb(p.selected)))
                    .when(!active, |d| d.text_color(rgb(p.muted))),
            );
        }
        bar.child(spacer())
            .child(button("创建过滤器", Act::Toggle(Popup::Rule), p, cx))
            .child(button("生成摘要", Act::Ask(Assist::Overview), p, cx).text_color(rgb(p.accent)))
    }
    fn mail_row(&self, i: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let r = &self.page.rows[i];
        let p = self.palette();
        let selected = self.selection.contains(&r.tid) || self.reader.tid == r.tid;
        let unread = r.has(UNREAD);
        let star = r.has(STAR);
        let dense = self.settings.compact;
        let split = self.reading() && self.settings.split;
        let mut line = click(("thread", r.tid as u64), Act::Open(r.tid), cx)
            .flex()
            .items_center()
            .w_full()
            .h(px(if split {
                75.
            } else if dense {
                36.
            } else {
                47.
            }))
            .px(px(if split { 7. } else { 14. }))
            .bg(rgb(if selected {
                p.selected
            } else if unread {
                p.sheet
            } else {
                p.subtle
            }))
            .when(
                self.keyboard_cursor && i == self.cursor && !self.reading(),
                |d| d.border_l_2().border_color(rgb(p.blue)).bg(rgb(p.chip)),
            )
            .border_b_1()
            .border_color(rgb(p.border))
            .hover(move |d| d.bg(rgb(if selected { p.selected } else { p.hover })));
        if !split {
            line = line.child(
                click(("check", r.id as u64), Act::Select(r.tid), cx)
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(29.))
                    .rounded_full()
                    .hover(move |d| d.bg(rgb(p.chip)))
                    .child(icon(
                        if selected { "checked" } else { "box" },
                        17.,
                        if selected { p.blue } else { p.faint },
                    )),
            );
        }
        let sc = if star {
            STAR_COLORS[(r.star as usize).min(11)]
        } else {
            p.faint
        };
        let label = display_name(&r.sender);
        let sender = if label.is_empty() {
            "未知发件人".to_string()
        } else {
            label.to_owned()
        };
        let subject = if r.subject.is_empty() {
            "（无主题）"
        } else {
            &r.subject
        };
        let make_text = |s: &str| {
            div()
                .text_size(px(13.5))
                .text_color(rgb(p.ink))
                .truncate()
                .when(unread, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(highlight(s, &self.page.highlights, p))
        };
        let when = text(
            time_label(r.ts, false),
            12.,
            if unread { p.ink } else { p.muted },
        )
        .whitespace_nowrap()
        .when(unread, |d| d.font_weight(FontWeight::SEMIBOLD));
        line = line.child(
            click(
                ("star", r.id as u64),
                Act::Star(r.star_id, if star { r.star } else { 0 }),
                cx,
            )
            .flex()
            .items_center()
            .justify_center()
            .size(px(29.))
            .rounded_full()
            .hover(move |d| d.bg(rgb(p.chip)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener({
                    let id = r.star_id;
                    move |this, _, w, cx| this.perform(Act::ShowStars(id), w, cx)
                }),
            )
            .child(if star {
                star_symbol(r.star, sc)
            } else {
                icon("star", 17., sc).into_any_element()
            }),
        );
        if split {
            return line.child(
                col()
                    .min_w_0()
                    .flex_1()
                    .pr(px(6.))
                    .child(
                        row()
                            .justify_between()
                            .child(make_text(&sender))
                            .child(when),
                    )
                    .child(make_text(subject))
                    .child(text(r.snippet.clone(), 12., p.muted).truncate()),
            );
        }
        line = line.child(
            row()
                .w(px(if self.narrow { 122. } else { 173. }))
                .flex_none()
                .gap(px(5.))
                .ml(px(7.))
                .pr(px(14.))
                .child(make_text(&sender))
                .when(r.count > 1, |d| {
                    d.child(text(r.count.to_string(), 12., p.muted))
                }),
        );
        if r.has(DRAFT) {
            line = line.child(badge("草稿", p.bad, p.chip).mr(px(7.)));
        }
        if !self.narrow
            && let Some((_, name)) = self.folders.iter().find(|(id, _)| r.labels.contains(id))
        {
            line = line.child(
                badge(
                    compact(name.rsplit('/').next().unwrap_or(name).trim(), 9),
                    p.muted,
                    p.chip,
                )
                .mr(px(9.)),
            );
        }
        line.child(
            row()
                .flex_1()
                .min_w_0()
                .gap(px(5.))
                .overflow_hidden()
                .child(make_text(subject).max_w(relative(0.69)).flex_shrink_0())
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(p.muted))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(highlight(
                            &format!("— {}", r.snippet),
                            &self.page.highlights,
                            p,
                        )),
                ),
        )
        .when(!r.files.is_empty(), |d| {
            d.child(icon("paperclip", 16., p.muted).ml(px(9.)))
        })
        .when(r.has(IMPORTANT), |d| {
            d.child(icon("important", 15., p.warm).ml(px(7.)))
        })
        .child(row().w(px(87.)).justify_end().flex_none().child(when))
    }
    fn list(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        if self.page.rows.is_empty() {
            if self.account() == LOCAL
                && self.query.is_empty()
                && self.folder == "in:inbox"
                && self.category == 0
                && !self.searching
            {
                return self.welcome(cx);
            }
            return col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(16.))
                .child(icon(
                    if self.query.is_empty() {
                        "inbox"
                    } else {
                        "search"
                    },
                    46.,
                    p.faint,
                ))
                .child(medium(
                    if self.searching {
                        "正在打开邮箱…"
                    } else if self.query.is_empty() {
                        "此处暂时没有邮件"
                    } else {
                        "没有找到匹配的邮件"
                    },
                    16.,
                    p.ink,
                ))
                .when(!self.query.is_empty(), |d| {
                    d.child(button("清除搜索", Act::Clear, p, cx))
                });
        }
        let view = cx.entity();
        let list = uniform_list("mail-rows", self.page.rows.len(), move |range, _, cx| {
            view.update(cx, |this, cx| {
                range
                    .filter(|&i| i < this.page.rows.len())
                    .map(|i| this.mail_row(i, cx))
                    .collect::<Vec<_>>()
            })
        })
        .track_scroll(&self.scroll)
        .size_full();
        div()
            .flex_1()
            .min_h_0()
            .size_full()
            .overflow_hidden()
            .child(list)
    }
    fn welcome(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        col()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .pb(px(40.))
            .gap(px(15.))
            .child(
                row()
                    .size(px(74.))
                    .justify_center()
                    .bg(rgb(p.chip))
                    .rounded(px(23.))
                    .child(icon("logo", 51., p.blue)),
            )
            .child(medium("欢迎使用 MailGull", 26., p.ink))
            .child(text(
                "邮件保存在你的 Mac 上，离线也能阅读和搜索。",
                14.,
                p.muted,
            ))
            .child(
                row()
                    .gap(px(12.))
                    .mt(px(8.))
                    .child(primary(
                        "添加普通邮箱",
                        Act::Server(account::Action::New),
                        cx,
                    ))
                    .child(button("连接 Gmail", Act::Login, p, cx).bg(rgb(p.chip)))
                    .child(
                        button("导入本地邮件", Act::Import, p, cx)
                            .border_1()
                            .border_color(rgb(p.border)),
                    ),
            )
            .child(button("先体验演示邮箱", Act::Switch(DEMO.into()), p, cx))
            .child(text(
                "支持 IMAP、POP3、SMTP 和 Gmail API，凭据保存在本机钥匙串。",
                12.,
                p.faint,
            ))
    }
    fn mail_panel(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let mut panel = col().size_full().min_w_0().child(self.toolbar(cx));
        if self.reading() {
            if self.settings.split {
                panel = panel.child(
                    row()
                        .items_start()
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .child(
                            col()
                                .w(px(if self.narrow { 245. } else { 326. }))
                                .h_full()
                                .border_r_1()
                                .border_color(rgb(p.border))
                                .flex_none()
                                .child(self.list(cx)),
                        )
                        .child(self.reader_view(cx)),
                );
            } else {
                panel = panel.child(self.reader_view(cx));
            }
        } else {
            if self.query.is_empty() && self.folder == "in:inbox" {
                panel = panel.child(self.tabs(cx));
            } else if !self.query.is_empty() {
                panel = panel.child(self.chips(cx));
                if self.ai.action.is_some() && self.draft.is_none() {
                    panel = panel.child(self.answer(cx));
                }
            } else {
                panel = panel.child(divider(p));
            }
            panel = panel.child(self.list(cx));
        }
        panel
    }
}

impl Render for Mailbox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.narrow = window.viewport_size().width < px(1080.);
        if let Some(f) = self.focus_after.take() {
            if let Some(editor) = self.editors.get(&f) {
                editor.read(cx).focus.clone().focus(window, cx);
            } else {
                self.root.focus(window, cx);
            }
        }
        self.after_paint(window, cx);
        let p = self.palette();
        let content = match self.screen {
            Screen::Mail => self.mail_panel(cx).into_any_element(),
            Screen::Settings => self.preferences(cx).into_any_element(),
            Screen::Subscriptions => self.subscription_view(cx).into_any_element(),
            Screen::Drafts | Screen::Queue => self.saved(cx).into_any_element(),
            Screen::InboxAI => self.inbox_ai(cx).into_any_element(),
        };
        let mut ui = col()
            .id("mailgull")
            .relative()
            .track_focus(&self.root)
            .size_full()
            .bg(rgb(p.base))
            .text_color(rgb(p.ink))
            .text_size(px(14.))
            .font_family(".AppleSystemUIFont")
            .on_action(
                cx.listener(|this, _: &crate::NewMail, w, cx| this.perform(Act::Compose, w, cx)),
            )
            .on_action(cx.listener(|this, _: &crate::CheckUpdate, w, cx| {
                this.screen = Screen::Settings;
                this.perform(Act::CheckUpdate, w, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::Search, _, cx| {
                if this.popup == Some(Popup::Server) {
                    return;
                }
                this.focus("q");
                this.hints = true;
                cx.notify();
            }))
            .on_key_down(cx.listener(Self::keyboard))
            .on_drop(cx.listener(|this, files: &ExternalPaths, w, cx| {
                if this.popup.is_none() {
                    this.perform(Act::ImportFiles(files.paths().to_vec()), w, cx);
                }
                cx.stop_propagation();
            }))
            .child(
                row()
                    .h(px(31.))
                    .pl(px(96.))
                    .pr(px(19.))
                    .gap(px(10.))
                    .flex_none()
                    .justify_end()
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
                    .when_some(self.update.available.as_ref(), |d, rel| {
                        d.child(
                            click("update-notice", Act::Screen(Screen::Settings), cx)
                                .px(px(8.))
                                .py(px(2.))
                                .rounded(px(6.))
                                .bg(rgb(p.chip))
                                .child(medium(format!("新版本 {}", rel.tag), 11., p.blue)),
                        )
                    })
                    .child(text(
                        match self.account() {
                            LOCAL => "本地邮箱".into(),
                            DEMO => "演示模式 · 不会向外投递".into(),
                            s => s.to_string(),
                        },
                        11.,
                        p.muted,
                    )),
            )
            .child(self.top(window, cx))
            .child(
                row()
                    .items_start()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .pr(px(15.))
                    .pb(px(15.))
                    .child(self.sidebar(cx))
                    .child(
                        col()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .bg(rgb(p.sheet))
                            .rounded(px(18.))
                            .overflow_hidden()
                            .child(content),
                    ),
            );
        if self.hints && self.popup.is_none() && self.editors["q"].read(cx).focus.is_focused(window)
        {
            ui = ui.child(self.suggestions(window, cx));
        }
        if self.draft.is_some() {
            ui = ui.child(self.compose_view(window, cx));
        }
        if let Some(which) = self.popup {
            ui = ui.child(self.overlay(which, cx));
        }
        if let Some(b) = &self.banner {
            ui = ui.child(
                row()
                    .absolute()
                    .bottom(px(26.))
                    .left(px(26.))
                    .max_w(px(625.))
                    .min_h(px(46.))
                    .px(px(16.))
                    .py(px(6.))
                    .gap(px(10.))
                    .occlude()
                    .bg(rgb(if b.bad { 0x772d2d } else { 0x242e3a }))
                    .shadow_lg()
                    .rounded(px(9.))
                    .child(text(b.message.clone(), 13., 0xffffff))
                    .when_some(b.undo, |d, id| {
                        d.child(button("撤销", Act::UndoSend(id), p, cx).text_color(rgb(0x9cc8ff)))
                    })
                    .child(
                        div()
                            .id("dismiss")
                            .cursor_pointer()
                            .px(px(4.))
                            .child(icon("close", 16., 0xeeeeee))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.banner = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        ui
    }
}
