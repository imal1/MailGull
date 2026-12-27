use super::*;

fn option(
    id: impl Into<ElementId>,
    glyph: &'static str,
    title: impl Into<SharedString>,
    action: Act,
    p: Palette,
    cx: &mut Context<Mailbox>,
) -> Stateful<Div> {
    click(id, action, cx)
        .flex()
        .items_center()
        .gap(px(13.))
        .flex_none()
        .h(px(39.))
        .px(px(13.))
        .rounded(px(8.))
        .hover(move |d| d.bg(rgb(p.hover)))
        .child(icon(glyph, 17., p.muted))
        .child(text(title, 13.5, p.ink).truncate())
}

impl Mailbox {
    pub(super) fn hints_for_query(&self) -> Vec<(&'static str, String)> {
        let q = self.query.trim();
        let history = self.db.suggestions(q, false).unwrap_or_default();
        let mut matches = history
            .into_iter()
            .map(|s| ("clock", s))
            .collect::<Vec<_>>();
        let (prefix, last) = q
            .rsplit_once(' ')
            .map_or(("", q), |(before, after)| (&q[..before.len() + 1], after));
        let (role, pattern) = last.split_once(':').unwrap_or(("from", last));
        let pattern = if matches!(role, "from" | "to" | "cc" | "bcc" | "deliveredto") {
            pattern
        } else {
            ""
        };
        if !pattern.is_empty() {
            for address in self
                .db
                .suggestions(pattern, true)
                .unwrap_or_default()
                .into_iter()
                .take(3)
            {
                let search = format!("{prefix}{role}:{address}");
                if !matches.iter().any(|(_, v)| v == &search) {
                    matches.push(("account", search));
                }
            }
        }
        for filter in [
            "is:unread",
            "has:attachment",
            "is:starred",
            "is:important",
            "after:",
            "filename:pdf",
            "category:promotions",
            "newer_than:7d",
        ] {
            if filter.starts_with(q)
                && matches.len() < 6
                && !matches.iter().any(|(_, v)| v == filter)
            {
                matches.push(("search", filter.to_owned()));
            }
        }
        matches.truncate(if q.is_empty() { 7 } else { 4 });
        matches
    }
    pub(super) fn hint_threads(&self) -> &[Summary] {
        if self.query.trim().is_empty()
            || self.searching
            || self.screen != Screen::Mail
            || self.page.offset != 0
        {
            return &[];
        }
        &self.page.rows[..self.page.rows.len().min(3)]
    }
    pub(super) fn suggestions(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let matches = self.hints_for_query();
        let p = self.palette();
        let left = if self.collapsed { 97. } else { 228. };
        let mut area = col()
            .absolute()
            .top(px(91.))
            .left(px(left))
            .w((w.viewport_size().width - px(left + 264.)).clamp(px(300.), px(756.)))
            .occlude()
            .rounded(px(17.))
            .shadow_lg()
            .p(px(9.))
            .bg(rgb(p.sheet))
            .border_1()
            .border_color(rgb(p.border));
        let count = matches.len();
        for (i, (glyph, value)) in matches.into_iter().take(7).enumerate() {
            area = area.child(
                option(
                    ("hint", i),
                    glyph,
                    value.clone(),
                    Act::ChooseQuery(value),
                    p,
                    cx,
                )
                .when(self.hint_idx == Some(i), |d| d.bg(rgb(p.selected))),
            );
        }
        let messages = self.hint_threads();
        if !messages.is_empty() {
            if count > 0 {
                area = area.child(divider(p));
            }
            area = area.child(text("匹配的邮件", 11.5, p.muted).pl(px(13.)).my(px(6.)));
            for (i, r) in messages.iter().enumerate() {
                let subject = if r.subject.is_empty() {
                    "（无主题）"
                } else {
                    &r.subject
                };
                let unread = r.has(UNREAD);
                area = area.child(
                    click(("match", r.tid as u64), Act::OpenHint(r.tid), cx)
                        .flex()
                        .items_center()
                        .gap(px(13.))
                        .h(px(39.))
                        .px(px(13.))
                        .rounded(px(8.))
                        .when(self.hint_idx == Some(count + i), |d| d.bg(rgb(p.selected)))
                        .hover(move |d| d.bg(rgb(p.hover)))
                        .child(icon("mail", 17., p.muted))
                        .child(
                            text(display_name(&r.sender).to_string(), 13., p.ink)
                                .w(px(if self.narrow { 72. } else { 108. }))
                                .flex_none()
                                .truncate()
                                .when(unread, |d| d.font_weight(FontWeight::SEMIBOLD)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_size(px(13.))
                                .text_color(rgb(p.ink))
                                .truncate()
                                .child(highlight(subject, &self.page.highlights, p)),
                        )
                        .when(r.has(FILE), |d| d.child(icon("paperclip", 15., p.muted)))
                        .child(text(time_label(r.ts, false), 12., p.muted).whitespace_nowrap()),
                );
            }
        }
        area.child(divider(p)).child(
            row()
                .mt(px(5.))
                .when(!messages.is_empty(), |d| {
                    d.child(button("全部结果", Act::Search, p, cx))
                })
                .child(button("高级搜索", Act::Toggle(Popup::Advanced), p, cx))
                .child(spacer())
                .child(button("清除历史", Act::ClearHistory, p, cx))
                .child(tool("hide-hints", "close", Act::Close, p, cx)),
        )
    }
    pub(super) fn overlay(&self, which: Popup, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let (name, width) = match which {
            Popup::Accounts => ("切换账号", 404.),
            Popup::Server => (
                if self.server.editing {
                    "服务器设置"
                } else {
                    "添加普通邮箱"
                },
                622.,
            ),
            Popup::Advanced => ("高级搜索", 562.),
            Popup::LabelEdit => (
                if self.edit_label.is_some() {
                    "编辑标签"
                } else {
                    "新建标签"
                },
                428.,
            ),
            Popup::RemoveLabel => ("移除标签", 435.),
            Popup::RemoveRule => ("移除过滤器", 435.),
            Popup::ApplyLabel => ("添加或移除标签", 380.),
            Popup::More => ("更多操作", 346.),
            Popup::MoveFolder => ("移动到服务器文件夹", 400.),
            Popup::KeepLocal(_) => ("停止重试此项同步", 416.),
            Popup::Stars => ("选择星标", 430.),
            Popup::Schedule => ("定时发送", 444.),
            Popup::Snooze => ("稍后提醒", 444.),
            Popup::Rule => ("创建过滤器", 497.),
            Popup::Disconnect => ("断开邮箱连接", 403.),
            Popup::Help => ("快捷键与搜索", 545.),
            Popup::Unsubscribe => ("管理订阅", 456.),
        };
        let mut body = col()
            .id("sheet")
            .overflow_y_scroll()
            .min_h_0()
            .gap(px(9.))
            .px(px(22.))
            .pb(px(20.));
        match which {
            Popup::Server => {
                body = body
                    .track_scroll(&self.server.scroll)
                    .child(self.server_form(cx));
            }
            Popup::Accounts => {
                for (i, id) in self.directory.accounts.iter().enumerate() {
                    body = body.child(
                        click(("account-switch", i), Act::Switch(id.clone()), cx)
                            .flex()
                            .items_center()
                            .gap(px(13.))
                            .px(px(12.))
                            .h(px(53.))
                            .flex_none()
                            .rounded(px(12.))
                            .when(id == self.account(), |d| d.bg(rgb(p.chip)))
                            .hover(move |d| d.bg(rgb(p.hover)))
                            .child(avatar(id, 32.))
                            .child(
                                text(
                                    match id.as_str() {
                                        DEMO => "演示邮箱".into(),
                                        LOCAL => "本地邮箱".into(),
                                        _ => id.clone(),
                                    },
                                    14.,
                                    p.ink,
                                )
                                .truncate(),
                            )
                            .child(spacer())
                            .when(id == self.account(), |d| {
                                d.child(icon("check", 16., p.blue))
                            }),
                    );
                }
                body = body
                    .child(divider(p))
                    .child(option(
                        "mail-connect",
                        "mail",
                        "添加普通邮箱",
                        Act::Server(account::Action::New),
                        p,
                        cx,
                    ))
                    .child(option(
                        "connect",
                        "plus",
                        "连接另一个 Gmail 账号",
                        Act::Login,
                        p,
                        cx,
                    ))
                    .child(option(
                        "import",
                        "folder",
                        "导入本地邮件",
                        Act::Import,
                        p,
                        cx,
                    ));
                if !self.directory.accounts.iter().any(|id| id == DEMO) {
                    body = body.child(option(
                        "demo",
                        "local",
                        "打开独立演示邮箱",
                        Act::Switch(DEMO.into()),
                        p,
                        cx,
                    ));
                }
                body = body.child(option(
                    "manage",
                    "settings",
                    "管理设置",
                    Act::Screen(Screen::Settings),
                    p,
                    cx,
                ));
            }
            Popup::Advanced => {
                for (label, key) in [
                    ("发件人", "from"),
                    ("收件人", "recipient"),
                    ("主题", "title"),
                    ("包含字词", "contains"),
                    ("不包含", "exclude"),
                    ("附件名称", "file"),
                ] {
                    body = body.child(self.field(label, key, 36.));
                }
                body = body
                    .child(
                        row()
                            .flex_none()
                            .gap(px(10.))
                            .child(text("日期范围", 13., p.muted).w(px(94.)).flex_none())
                            .child(self.input("after", 36.))
                            .child(text("至", 13., p.muted).flex_none())
                            .child(self.input("before", 36.)),
                    )
                    .child(
                        row()
                            .flex_none()
                            .gap(px(10.))
                            .child(text("邮件大小", 13., p.muted).w(px(94.)).flex_none())
                            .child(
                                button(
                                    if self.smaller { "小于" } else { "大于" },
                                    Act::ToggleSetting("smaller"),
                                    p,
                                    cx,
                                )
                                .bg(rgb(p.chip)),
                            )
                            .child(self.input("size", 36.)),
                    )
                    .child(
                        row()
                            .gap(px(22.))
                            .flex_none()
                            .child(self.toggle("有附件", "has-file", self.include_attachment, cx))
                            .child(self.toggle(
                                "包含垃圾邮件与回收站",
                                "include-hidden",
                                self.include_hidden,
                                cx,
                            )),
                    )
                    .child(
                        row()
                            .flex_none()
                            .mt(px(9.))
                            .child(button("重置", Act::ResetAdvanced, p, cx))
                            .child(spacer())
                            .child(button("创建过滤器", Act::RuleFromForm, p, cx))
                            .child(primary("搜索", Act::Advanced, cx)),
                    );
            }
            Popup::LabelEdit => {
                let mut colors = row().gap(px(13.)).my(px(8.)).flex_none();
                let selected = if self.label_color.is_empty() {
                    self.edit_label
                        .as_deref()
                        .and_then(|id| self.db.label_color(id).ok())
                        .unwrap_or_default()
                } else {
                    self.label_color.clone()
                };
                for (i, hex) in LABEL_COLORS.iter().enumerate() {
                    colors = colors.child(
                        click(("color", i), Act::LabelColor(hex.to_string()), cx)
                            .size(px(27.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(u32::from_str_radix(&hex[1..], 16).unwrap_or(p.muted)))
                            .when(selected == *hex, |s| s.child(icon("check", 17., 0xffffff))),
                    );
                }
                body = body
                    .child(self.input("label", 40.))
                    .child(text("使用斜杠建立嵌套标签，例如 工作/评审。", 12., p.muted))
                    .child(colors)
                    .child(
                        row()
                            .mt(px(10.))
                            .when(self.edit_label.is_some(), |r| {
                                r.child(
                                    button("移除标签", Act::Toggle(Popup::RemoveLabel), p, cx)
                                        .text_color(rgb(p.bad)),
                                )
                            })
                            .child(spacer())
                            .child(primary(
                                if self.edit_label.is_some() {
                                    "保存"
                                } else if self.apply_label {
                                    "创建并应用"
                                } else {
                                    "创建"
                                },
                                Act::SaveLabel,
                                cx,
                            )),
                    )
            }
            Popup::RemoveLabel => {
                let selected = self
                    .folders
                    .iter()
                    .find(|(id, _)| Some(id) == self.edit_label.as_ref());
                if let Some((id, title)) = selected {
                    let scope = if self.gmail() && !id.starts_with("local:") {
                        "Gmail 和本机"
                    } else {
                        "本机"
                    };
                    body = body
                        .child(text(
                            format!("从{scope}移除「{title}」？所有邮件均会保留，子标签独立保留。"),
                            14.,
                            p.ink,
                        ))
                        .child(
                            row()
                                .justify_end()
                                .mt(px(12.))
                                .child(button("取消", Act::Close, p, cx))
                                .child(primary("移除标签", Act::DeleteLabel, cx).bg(rgb(p.bad))),
                        );
                }
            }
            Popup::RemoveRule => {
                if let Some(rule) = self
                    .settings
                    .filters
                    .iter()
                    .find(|r| r.id == self.removing_rule)
                {
                    body = body
                        .child(text(
                            if self.gmail() {
                                "将从 Gmail 和本机移除这条规则。"
                            } else {
                                "将从本机移除这条规则。"
                            },
                            14.,
                            p.ink,
                        ))
                        .child(text(rule.query.clone(), 13., p.muted))
                        .child(
                            row()
                                .justify_end()
                                .mt(px(12.))
                                .child(button("取消", Act::Close, p, cx))
                                .child(
                                    primary("移除过滤器", Act::RemoveRule(rule.id.clone()), cx)
                                        .bg(rgb(p.bad)),
                                ),
                        );
                }
            }
            Popup::ApplyLabel => {
                if self
                    .folders
                    .iter()
                    .all(|(uid, _)| uid.starts_with("imap-folder:"))
                {
                    body = body.child(text("当前没有自定义标签。", 13., p.muted));
                }
                for (i, (uid, title)) in self.folders.iter().enumerate() {
                    if uid.starts_with("imap-folder:") {
                        continue;
                    }
                    let active = if self.reading() {
                        self.reader.messages.iter().all(|m| m.labels.contains(uid))
                    } else {
                        self.page
                            .rows
                            .iter()
                            .filter(|r| self.selection.contains(&r.tid))
                            .all(|r| r.labels.contains(uid))
                    };
                    body = body.child(option(
                        ("choose-label", i),
                        if active { "checked" } else { "box" },
                        title.clone(),
                        Act::Label(uid.clone()),
                        p,
                        cx,
                    ));
                }
                body = body.child(divider(p)).child(option(
                    "new-label",
                    "plus",
                    "新建标签",
                    Act::Toggle(Popup::LabelEdit),
                    p,
                    cx,
                ));
            }
            Popup::MoveFolder => {
                body = body.child(text(
                    "移动所选会话中可同步的邮件。独立导入的邮件和草稿保留在原处。",
                    13.,
                    p.muted,
                ));
                for (i, (role, title)) in self.destinations.iter().enumerate() {
                    body = body.child(option(
                        ("move-destination", i),
                        "folder",
                        title.strip_prefix("服务器/").unwrap_or(title).to_string(),
                        Act::MoveTo(role.clone()),
                        p,
                        cx,
                    ));
                }
            }
            Popup::KeepLocal(id) => {
                body=body.child(text("不再重试这项标记、移动或保存副本操作。本机邮件会保留，已投递邮件不会再次发送。服务器之后的更新仍会同步。",14.,p.ink))
                .child(row().mt(px(8.)).justify_end().child(button("取消",Act::Close,p,cx)).child(primary("仅保留本机",Act::KeepLocal(id),cx)));
            }
            Popup::More => {
                if self.reading() || !self.selection.is_empty() {
                    if !self.destinations.is_empty() {
                        body = body.child(option(
                            "folder-move",
                            "folder",
                            "移动到服务器文件夹",
                            Act::Toggle(Popup::MoveFolder),
                            p,
                            cx,
                        ));
                    }
                    for (label, glyph, key) in [
                        ("标为已读", "read", "read"),
                        ("标为未读", "mail", "unread"),
                        ("加星标", "star", "star"),
                        ("标为重要", "important", "important"),
                        ("取消重要标记", "tag", "unimportant"),
                        ("忽略会话", "mute", "mute"),
                        ("移到收件箱", "inbox", "inbox"),
                        ("归档", "archive", "archive"),
                        ("移到垃圾邮件", "spam", "spam"),
                        ("移到回收站", "trash", "trash"),
                    ] {
                        body =
                            body.child(option(label, glyph, label, Act::Mark(key.into()), p, cx));
                    }
                } else {
                    body = body
                        .child(option(
                            "select-page",
                            "checked",
                            "选择当前页",
                            Act::SelectPage,
                            p,
                            cx,
                        ))
                        .child(option(
                            "filter",
                            "tune",
                            "创建过滤器",
                            Act::Toggle(Popup::Rule),
                            p,
                            cx,
                        ))
                        .child(option(
                            "from-disk",
                            "folder",
                            "导入 EML / MBOX",
                            Act::Import,
                            p,
                            cx,
                        ))
                        .child(option(
                            "keyboard",
                            "updates",
                            "快捷键与搜索",
                            Act::Toggle(Popup::Help),
                            p,
                            cx,
                        ));
                }
            }
            Popup::Stars => {
                let mut choices = row().flex_wrap().gap(px(8.));
                for (i, name) in [
                    "黄色星标",
                    "橙色星标",
                    "红色星标",
                    "紫色星标",
                    "蓝色星标",
                    "绿色星标",
                    "红色感叹号",
                    "橙色双箭头",
                    "黄色感叹号",
                    "绿色对勾",
                    "蓝色信息",
                    "紫色问号",
                ]
                .into_iter()
                .enumerate()
                {
                    let color = STAR_COLORS[i];
                    choices = choices.child(
                        click(("pick-star", i), Act::Star(self.star_target, i as u8), cx)
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .w(px(178.))
                            .h(px(37.))
                            .pl(px(9.))
                            .rounded(px(10.))
                            .hover(move |d| d.bg(rgb(p.hover)))
                            .child(star_symbol(i as u8, color))
                            .child(text(name, 13., p.ink)),
                    );
                }
                body = body
                    .child(choices)
                    .child(text("再次点击相同星标即可移除。", 12., p.muted));
            }
            Popup::Schedule | Popup::Snooze => {
                let send = which == Popup::Schedule;
                body = body.child(text(
                    if send {
                        "邮件将在这台 Mac 上等待投递，退出期间到期的邮件会在下次启动后处理。"
                    } else {
                        "邮件将在所选时间回到收件箱。"
                    },
                    13.,
                    p.muted,
                ));
                for (label, delta) in [("一小时后", 3600), ("明天此时", 86400), ("一周后", 604800)]
                {
                    body = body.child(option(
                        label,
                        "clock",
                        format!("{label}　　 {}", time_label(now() + delta, true)),
                        if send {
                            Act::SetSchedule(delta)
                        } else {
                            Act::Snooze(delta)
                        },
                        p,
                        cx,
                    ));
                }
                body = body
                    .child(divider(p))
                    .child(self.field("本地时间", "date", 38.))
                    .child(row().justify_end().mt(px(8.)).child(primary(
                        if send {
                            "确认定时发送"
                        } else {
                            "设置提醒"
                        },
                        if send {
                            Act::Send(true)
                        } else {
                            Act::Snooze(0)
                        },
                        cx,
                    )));
            }
            Popup::Rule => {
                body = body
                    .child(text("符合以下搜索条件的新邮件", 13., p.muted))
                    .child(self.input("rule", 39.))
                    .child(
                        text(
                            if self.gmail() {
                                "执行操作 · 每条 Gmail 规则最多添加一个自定义标签"
                            } else {
                                "执行操作"
                            },
                            13.,
                            p.muted,
                        )
                        .mt(px(8.)),
                    );
                let mut ops = row().flex_wrap().gap(px(8.));
                let mut actions = vec![
                    ("跳过收件箱", "INBOX", false),
                    ("标为已读", "UNREAD", false),
                    ("加星标", "STARRED", true),
                    ("标为重要", "IMPORTANT", true),
                    ("不标为重要", "IMPORTANT", false),
                    ("不标为垃圾邮件", "SPAM", false),
                    ("放入回收站", "TRASH", true),
                ];
                for (uid, label) in &self.folders {
                    if !uid.starts_with("imap-folder:")
                        && (!self.gmail() || !uid.starts_with("local:"))
                    {
                        actions.push((label, uid, true));
                    }
                }
                for (i, (title, tag, add)) in actions.into_iter().enumerate() {
                    let checked = if add {
                        &self.filter_changes.add
                    } else {
                        &self.filter_changes.remove
                    }
                    .iter()
                    .any(|v| v == tag);
                    ops = ops.child(
                        option(
                            ("rule-action", i),
                            if checked { "checked" } else { "box" },
                            title.to_string(),
                            Act::RuleAction(tag.into(), add),
                            p,
                            cx,
                        )
                        .bg(rgb(p.subtle)),
                    );
                }
                body = body.child(ops.flex_none()).child(
                    row().justify_end().mt(px(12.)).flex_none().child(primary(
                        "保存过滤器",
                        Act::SaveRule,
                        cx,
                    )),
                );
            }
            Popup::Disconnect => {
                body = body
                    .child(text(
                        format!(
                            "将删除 {} 在本机保存的登录凭据。邮件缓存和本地草稿会保留。",
                            self.account()
                        ),
                        14.,
                        p.ink,
                    ))
                    .child(
                        row()
                            .justify_end()
                            .mt(px(12.))
                            .child(button("取消", Act::Close, p, cx))
                            .child(primary("断开", Act::Disconnect, cx).bg(rgb(p.bad))),
                    );
            }
            Popup::Unsubscribe => {
                if let Some(request) = &self.unsubscribe {
                    body = body.child(text(
                        "退订操作需要你确认。请核对收件人或链接的来源。",
                        13.,
                        p.ink,
                    ));
                    if !request.address.is_empty() {
                        body = body
                            .child(divider(p))
                            .child(text(request.address.clone(), 13., p.muted))
                            .child(row().justify_end().child(primary(
                                "创建退订草稿",
                                Act::Unsubscribe(true),
                                cx,
                            )));
                    }
                    if !request.https.is_empty() {
                        body = body
                            .child(divider(p))
                            .child(text(compact(&request.https, 210), 12., p.muted))
                            .child(row().justify_end().child(button(
                                "仅复制链接",
                                Act::Unsubscribe(false),
                                p,
                                cx,
                            )));
                    }
                }
            }
            Popup::Help => {
                for (keys, name) in [
                    ("⌘ N  /  C", "写邮件"),
                    ("⌘ F  /  /", "搜索邮件"),
                    ("J / K · O", "下一封 / 上一封 · 打开"),
                    ("X · S · E", "选择 · 星标 · 归档"),
                    ("R · A · F", "回复 · 回复全部 · 转发"),
                    ("⌘ 回车", "发送当前草稿"),
                    ("Esc", "关闭面板、保存草稿或返回"),
                    ("右键点星标", "选择不同颜色和符号"),
                ] {
                    body = body.child(
                        row()
                            .flex_none()
                            .child(medium(keys, 13., p.blue).w(px(162.)))
                            .child(text(name, 13., p.ink)),
                    );
                }
                body = body
                    .child(divider(p))
                    .child(medium("点击试用搜索条件", 14., p.ink));
                for q in [
                    "is:unread has:attachment",
                    "{from:me to:me} newer_than:7d",
                    "subject:(发票 OR 报销) -in:trash",
                    "filename:pdf larger:100K",
                    "\"项目 AROUND 6 评审\"",
                ] {
                    body = body.child(option(q, "search", q, Act::ChooseQuery(q.into()), p, cx));
                }
            }
        }
        let sheet = col()
            .w(px(width))
            .max_w(relative(0.96))
            .max_h(relative(0.92))
            .min_h_0()
            .bg(rgb(p.sheet))
            .rounded(px(20.))
            .shadow_xl()
            .occlude()
            .child(
                row()
                    .h(px(59.))
                    .pl(px(23.))
                    .pr(px(13.))
                    .flex_none()
                    .justify_between()
                    .child(medium(name, 18., p.ink))
                    .child(tool("sheet-close", "close", Act::Close, p, cx)),
            )
            .child(body)
            .when(which == Popup::Server, |d| d.child(self.server_footer(cx)));
        row()
            .absolute()
            .inset_0()
            .justify_center()
            .occlude()
            .child(
                click("backdrop", Act::Close, cx)
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x12254444))
                    .cursor_default(),
            )
            .child(sheet)
    }
}
