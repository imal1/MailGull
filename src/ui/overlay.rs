use super::*;

pub(super) fn option(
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
        .gap(px(8.))
        .flex_none()
        .h(px(30.))
        .px(px(10.))
        .rounded(px(8.))
        .hover(move |d| d.bg(rgb(p.hover)))
        .when(matches!(glyph, "box" | "checked"), |d| {
            let checked = glyph == "checked";
            d.role(Role::CheckBox)
                .aria_toggled(if checked {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .child(check_box(checked, false, p))
        })
        .when(!matches!(glyph, "box" | "checked"), |d| {
            d.child(icon(glyph, 15., p.muted))
        })
        .child(text(title, 13., p.ink).truncate())
}

impl Mailbox {
    pub(super) fn hints_for_query(&self) -> Vec<(&'static str, String)> {
        let q = self.query.trim();
        let history = self.db.suggestions(q, false).unwrap_or_default();
        let mut matches = history
            .into_iter()
            .map(|s| ("clock", s))
            .collect::<Vec<_>>();
        if q.is_empty() {
            if matches.is_empty() {
                matches.extend(
                    ["is:unread", "has:attachment", "is:starred", "newer_than:7d"]
                        .map(|filter| ("search", filter.to_owned())),
                );
            }
            matches.truncate(4);
            return matches;
        }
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
        matches.truncate(4);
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
        let layout = self.layout;
        let title = if !self.query.trim().is_empty() {
            "匹配的会话"
        } else if matches.first().is_some_and(|(glyph, _)| *glyph == "clock") {
            "搜索历史"
        } else {
            "常用搜索"
        };
        let mut area = col()
            .absolute()
            .top(px((layout.top + layout::Metrics::SEARCH_H) * 0.5 + 4.))
            .left(px(layout.search_x - 1.))
            .w(px(layout.suggestions_w))
            .max_h(w.viewport_size().height - px(layout.top + 8.))
            .occlude()
            .rounded(px(12.))
            .shadow_lg()
            .p(px(5.))
            .bg(tint(
                p.sheet,
                0.98 * (1. - self.glass_level() as f32 * 0.0013),
            ))
            .border_1()
            .border_color(if self.settings.dark {
                rgba(0xdaeaff36)
            } else {
                rgba(0xffffffcc)
            })
            .child(
                text(title, 11.5, p.faint)
                    .font_weight(FontWeight::MEDIUM)
                    .px(px(10.))
                    .py(px(4.))
                    .flex_none(),
            );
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
                        .gap(px(9.))
                        .h(px(32.))
                        .flex_none()
                        .px(px(10.))
                        .rounded(px(8.))
                        .when(self.hint_idx == Some(count + i), |d| d.bg(rgb(p.selected)))
                        .hover(move |d| d.bg(rgb(p.hover)))
                        .child(icon("mail", 15., p.muted))
                        .child(
                            text(display_name(&r.sender).to_string(), 12.5, p.ink)
                                .w(px(if self.narrow { 68. } else { 96. }))
                                .flex_none()
                                .truncate()
                                .when(unread, |d| d.font_weight(FontWeight::SEMIBOLD)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_size(px(12.5))
                                .text_color(rgb(p.ink))
                                .truncate()
                                .child(highlight(subject, &self.page.highlights, p)),
                        )
                        .when(r.has(FILE), |d| d.child(icon("paperclip", 13.5, p.muted)))
                        .child(text(time_label(r.ts, false), 11.5, p.muted).whitespace_nowrap()),
                );
            }
        }
        area.child(divider(p).my(px(4.))).child(
            row()
                .gap(px(6.))
                .child(button("全部结果", Act::Search, p, cx))
                .child(button("高级搜索", Act::Toggle(Popup::Advanced), p, cx))
                .child(spacer())
                .child(button("清除历史", Act::ClearHistory, p, cx))
                .when(!messages.is_empty(), |d| {
                    d.child(tool("hide-hints", "close", Act::Close, p, cx))
                }),
        )
    }
    pub(super) fn dialog_input(&self, key: &str) -> Div {
        let p = self.palette();
        self.input(key, 32.)
            .px(px(10.))
            .rounded(px(8.))
            .border_color(tint(p.ink, 0.095))
            .bg(tint(p.sheet, 0.65))
    }

    pub(super) fn dialog_field(&self, title: &'static str, control: impl IntoElement) -> Div {
        col()
            .min_w_0()
            .flex_none()
            .gap(px(4.))
            .child(
                text(title, 12.5, self.palette().ink)
                    .line_height(px(17.))
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(control)
    }

    pub(super) fn overlay(&self, which: Popup, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let (name, width) = match which {
            Popup::Accounts => ("切换邮箱", 290.),
            Popup::Server => (
                if self.server.editing {
                    "服务器设置"
                } else {
                    "添加邮箱"
                },
                520.,
            ),
            Popup::Smart => ("智能搜信", 440.),
            Popup::RuleMatch => ("创建过滤器 · 匹配条件", 490.),
            Popup::Advanced => ("高级搜索", 490.),
            Popup::LabelEdit => (
                if self.edit_label.is_some() {
                    "编辑标签"
                } else {
                    "新建标签"
                },
                380.,
            ),
            Popup::RemoveLabel => ("移除标签", 380.),
            Popup::RemoveRule => ("移除过滤器", 380.),
            Popup::DiscardDraft => ("丢弃草稿？", 370.),
            Popup::ApplyLabel => ("为会话添加标签", 360.),
            Popup::More => ("更多操作", 196.),
            Popup::Selection => ("选择范围", 146.),
            Popup::Writing => ("帮我写", 144.),
            Popup::MoveFolder => ("移至文件夹", 340.),
            Popup::KeepLocal(_) => ("停止重试此项同步", 370.),
            Popup::Stars => ("选择星标", 420.),
            Popup::Schedule => ("定时发送", 380.),
            Popup::Snooze | Popup::RowSnooze(_) => ("稍后提醒", 380.),
            Popup::Rule => ("选择过滤操作", 410.),
            Popup::Disconnect => ("断开邮箱连接", 370.),
            Popup::Help => ("快捷键与搜索帮助", 460.),
            Popup::Unsubscribe => ("管理订阅", 400.),
        };
        let menu = matches!(
            which,
            Popup::Accounts | Popup::More | Popup::Selection | Popup::Writing
        );
        let dialog_h = (self.layout.height * 0.86).min(740.).round();
        let mut confirm = None;
        let mut body = col()
            .id("sheet")
            .overflow_y_scroll()
            .min_h_0()
            .gap(px(if menu { 0. } else { 8. }))
            .px(px(if menu { 5. } else { 16. }))
            .py(px(if menu { 5. } else { 14. }));
        match which {
            Popup::Server => {
                body = self.server_form(cx);
            }
            Popup::Accounts => {
                body = body.child(
                    row()
                        .flex_none()
                        .h(px(26.))
                        .pl(px(10.))
                        .pr(px(4.))
                        .child(text(name, 11.5, p.faint).font_weight(FontWeight::MEDIUM))
                        .child(spacer())
                        .child(tool("import", "folder", Act::Import, p, cx).size(px(24.))),
                );
                for (i, id) in self.directory.accounts.iter().enumerate() {
                    body = body.child(
                        click(("account-switch", i), Act::Switch(id.clone()), cx)
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(10.))
                            .h(px(32.))
                            .flex_none()
                            .rounded(px(8.))
                            .when(id == self.account(), |d| d.bg(rgb(p.selected)))
                            .hover(move |d| d.bg(rgb(p.hover)))
                            .child(icon(
                                if id == self.account() {
                                    "check"
                                } else if id == LOCAL {
                                    "local"
                                } else {
                                    "account"
                                },
                                15.,
                                p.muted,
                            ))
                            .child(
                                text(
                                    match id.as_str() {
                                        LOCAL => "本地邮箱".into(),
                                        _ => id.clone(),
                                    },
                                    13.,
                                    p.ink,
                                )
                                .truncate(),
                            )
                            .child(spacer())
                            .when(id == LOCAL || id == self.account() && self.remote(), |d| {
                                let provider = if id == LOCAL {
                                    "本地"
                                } else if self.gmail() {
                                    "Gmail"
                                } else if self.remote_flags() {
                                    "IMAP"
                                } else {
                                    "POP3"
                                };
                                d.child(text(provider, 11.5, p.faint).flex_none())
                            }),
                    );
                }
                body = body
                    .child(divider(p).my(px(4.)))
                    .child(option(
                        "mail-connect",
                        "plus",
                        "添加邮箱",
                        Act::Server(account::Action::New),
                        p,
                        cx,
                    ))
                    .when(oauth::google_client_id().is_some(), |d| {
                        d.child(option(
                            "connect",
                            "plus",
                            "使用 Google 登录",
                            Act::Login,
                            p,
                            cx,
                        ))
                    });
                body = body.child(option(
                    "manage",
                    "settings",
                    "管理邮箱",
                    Act::Preference(Preference::Accounts),
                    p,
                    cx,
                ));
            }
            Popup::Smart => {
                let mut examples = row().flex_none().gap(px(6.)).flex_wrap();
                for sample in [
                    "最近一周有附件的未读邮件",
                    "关于评审的邮件",
                    "带星标的旅行邮件",
                ] {
                    examples = examples.child(
                        click(sample, Act::SmartQuery(Some(sample)), cx)
                            .flex()
                            .justify_center()
                            .items_center()
                            .flex_none()
                            .h(px(26.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .bg(rgb(p.chip))
                            .hover(move |d| d.bg(rgb(p.selected)))
                            .child(text(sample, 12., p.on_chip).font_weight(FontWeight::MEDIUM)),
                    );
                }
                body = body
                    .gap(px(11.))
                    .child(self.dialog_field("想找什么邮件？", self.dialog_input("ask")))
                    .child(examples)
                    .child(
                        text(
                            "可使用时间、标签和邮件状态搜索，已启用的本机模型可生成摘要。",
                            12.,
                            p.faint,
                        )
                        .line_height(px(18.))
                        .flex_none(),
                    );
                confirm = Some(("查找", Act::SmartQuery(None)));
            }
            Popup::Advanced | Popup::RuleMatch => {
                let field = |label: &'static str, key: &'static str| {
                    self.dialog_field(label, self.dialog_input(key))
                };
                let pair = || row().items_start().flex_none().gap(px(10.));
                let unread = query::forms::active_filters(&self.get("contains", cx))
                    .iter()
                    .any(|term| term == "is:unread");
                body = body
                    .gap(px(11.))
                    .child(
                        pair()
                            .child(field("发件人", "from").flex_1())
                            .child(field("收件人", "recipient").flex_1()),
                    )
                    .child(field("主题", "title"))
                    .child(field("包含字词", "contains"))
                    .child(field("不包含", "exclude"))
                    .child(
                        pair()
                            .child(field("起始日期", "after").flex_1())
                            .child(field("截止日期", "before").flex_1()),
                    )
                    .child(
                        pair()
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(4.))
                                    .child(
                                        text("邮件大小", 12.5, p.ink)
                                            .line_height(px(17.))
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .child(
                                        click("smaller", Act::ToggleSetting("smaller"), cx)
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .h(px(32.))
                                            .px(px(10.))
                                            .border_1()
                                            .rounded(px(8.))
                                            .border_color(tint(p.ink, 0.095))
                                            .bg(tint(p.sheet, 0.65))
                                            .child(text(
                                                if self.smaller { "小于" } else { "大于" },
                                                13.,
                                                p.ink,
                                            ))
                                            .child(icon("chev", 13., p.ink)),
                                    ),
                            )
                            .child(field("大小数值", "size").flex_1()),
                    )
                    .child(
                        row()
                            .h(px(26.))
                            .flex_none()
                            .child(self.toggle("含附件", "has-file", self.include_attachment, cx))
                            .child(self.toggle("仅未读", "advanced-unread", unread, cx))
                            .child(spacer())
                            .child(
                                button(
                                    if self.advanced_more {
                                        "收起条件"
                                    } else {
                                        "更多条件"
                                    },
                                    Act::ToggleSetting("advanced-more"),
                                    p,
                                    cx,
                                )
                                .h(px(26.)),
                            ),
                    )
                    .when(self.advanced_more, |d| {
                        d.child(field("附件名称", "file")).child(self.toggle(
                            "包含垃圾邮件与回收站",
                            "include-hidden",
                            self.include_hidden,
                            cx,
                        ))
                    });
            }
            Popup::LabelEdit => {
                let mut colors = row().gap(px(10.)).p(px(2.)).flex_none();
                let remote = self.gmail()
                    && self
                        .edit_label
                        .as_deref()
                        .is_none_or(|id| !id.starts_with("local:"));
                let swatches = if remote {
                    LABEL_COLORS
                } else {
                    [
                        "#2578ed", "#8d55d9", "#119971", "#ec8927", "#ea5780", "#3baac6",
                        "#64738e", "#c13e4a",
                    ]
                };
                let selected = if self.label_color.is_empty() {
                    self.edit_label
                        .as_deref()
                        .and_then(|id| self.db.label_color(id).ok())
                        .unwrap_or_default()
                } else {
                    self.label_color.clone()
                };
                for (i, hex) in swatches.iter().enumerate() {
                    let tone = u32::from_str_radix(&hex[1..], 16).unwrap_or(p.muted);
                    let active = selected == *hex;
                    colors = colors.child(
                        click(("color", i), Act::LabelColor(hex.to_string()), cx)
                            .size(px(24.))
                            .flex_none()
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(tone))
                            .aria_label(format!("选择颜色 {hex}"))
                            .when(active, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .inset(px(-3.))
                                        .rounded_full()
                                        .border_2()
                                        .border_color(rgb(tone)),
                                )
                                .child(icon("check", 13., 0xffffff))
                            }),
                    );
                }
                body = body
                    .gap(px(11.))
                    .child(self.dialog_field("标签名称", self.dialog_input("label")))
                    .child(
                        text("使用斜杠创建嵌套标签。", 12., p.muted)
                            .line_height(px(18.))
                            .flex_none(),
                    )
                    .child(colors);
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
                            13.,
                            p.ink,
                        ))
                        .child(
                            row()
                                .justify_end()
                                .mt(px(8.))
                                .gap(px(6.))
                                .child(button("取消", Act::Close, p, cx))
                                .child(primary("移除标签", Act::DeleteLabel, p, cx).bg(rgb(p.bad))),
                        );
                }
            }
            Popup::DiscardDraft => {
                body = body.child(
                    text("这份本机草稿和随附文件将被移除。", 13., p.ink)
                        .line_height(px(20.))
                        .flex_none(),
                );
                confirm = Some(("丢弃", Act::Discard));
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
                            13.,
                            p.ink,
                        ))
                        .child(text(rule.query.clone(), 12.5, p.muted))
                        .child(
                            row()
                                .justify_end()
                                .mt(px(8.))
                                .gap(px(6.))
                                .child(button("取消", Act::Close, p, cx))
                                .child(
                                    primary("移除过滤器", Act::RemoveRule(rule.id.clone()), p, cx)
                                        .bg(rgb(p.bad)),
                                ),
                        );
                }
            }
            Popup::ApplyLabel => {
                let mut choices = col().flex_none().gap(px(6.));
                if self
                    .folders
                    .iter()
                    .all(|(uid, _)| uid.starts_with("imap-folder:"))
                {
                    choices = choices.child(text("当前没有自定义标签。", 12.5, p.muted));
                }
                for (i, (uid, title)) in self.folders.iter().enumerate() {
                    if uid.starts_with("imap-folder:") {
                        continue;
                    }
                    let mut yes = false;
                    let mut no = false;
                    if self.label_changes.add.contains(uid) {
                        yes = true;
                    } else if self.label_changes.remove.contains(uid) {
                        no = true;
                    } else if self.reading() {
                        for m in &self.reader.messages {
                            yes |= m.labels.contains(uid);
                            no |= !m.labels.contains(uid);
                        }
                    } else {
                        for r in self
                            .page
                            .rows
                            .iter()
                            .filter(|r| self.selection.contains(&r.tid))
                        {
                            yes |= r.labels.contains(uid);
                            no |= !r.labels.contains(uid);
                        }
                    }
                    choices = choices.child(
                        click(("choose-label", i), Act::Label(uid.clone()), cx)
                            .flex()
                            .items_center()
                            .flex_none()
                            .h(px(26.))
                            .gap(px(7.))
                            .role(Role::CheckBox)
                            .aria_toggled(if yes && no {
                                Toggled::Mixed
                            } else if yes {
                                Toggled::True
                            } else {
                                Toggled::False
                            })
                            .child(check_box(yes && !no, yes && no, p))
                            .child(text(title.clone(), 13., p.ink).truncate()),
                    );
                }
                body = body.gap(px(10.)).child(choices).child(
                    click("new-label", Act::Toggle(Popup::LabelEdit), cx)
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .h(px(28.))
                        .gap(px(5.))
                        .rounded_full()
                        .hover(move |d| d.bg(rgb(p.hover)))
                        .child(icon("plus", 15., p.blue))
                        .child(text("新建标签", 12.5, p.blue)),
                );
                confirm = Some(("应用", Act::ApplyLabels));
            }
            Popup::MoveFolder => {
                body = body.gap(px(4.));
                for (key, title) in [
                    ("inbox", "收件箱"),
                    ("archive", "已归档"),
                    ("spam", "垃圾邮件"),
                    ("trash", "回收站"),
                ] {
                    body = body.child(option(key, "folder", title, Act::Mark(key.into()), p, cx));
                }
                for (i, (role, title)) in self.destinations.iter().enumerate() {
                    body = body.child(
                        option(
                            ("move-destination", i),
                            "folder",
                            title.clone(),
                            Act::MoveTo(role.clone()),
                            p,
                            cx,
                        )
                        .tooltip(tooltip(
                            "仅移动可同步的邮件，独立导入的邮件和草稿保留在原处。",
                        )),
                    );
                }
            }
            Popup::KeepLocal(id) => {
                body = body
                    .child(text(
                        "不再重试这项标记、移动或保存副本操作。本机邮件会保留，已投递邮件不会再次发送。服务器之后的更新仍会同步。",
                        13.,
                        p.ink,
                    ))
                    .child(
                        row()
                            .mt(px(8.))
                            .gap(px(6.))
                            .justify_end()
                            .child(button("取消", Act::Close, p, cx))
                            .child(primary("仅保留本机", Act::KeepLocal(id), p, cx)),
                    );
            }
            Popup::Writing => {
                for task in [
                    Assist::Complete,
                    Assist::Polish,
                    Assist::Friendly,
                    Assist::Shorten,
                    Assist::Proofread,
                ] {
                    body = body.child(option(
                        task.title(),
                        "spark",
                        task.title(),
                        Act::Ask(task),
                        p,
                        cx,
                    ));
                }
            }
            Popup::Selection => {
                for (label, action) in [
                    ("全部", Act::SelectPage),
                    ("无", Act::SelectMatching(None)),
                    ("已读", Act::SelectMatching(Some((UNREAD, false)))),
                    ("未读", Act::SelectMatching(Some((UNREAD, true)))),
                    ("已加星标", Act::SelectMatching(Some((STAR, true)))),
                    ("未加星标", Act::SelectMatching(Some((STAR, false)))),
                ] {
                    body = body.child(option(label, "check", label, action, p, cx));
                }
            }
            Popup::More => {
                if self.reading() || !self.selection.is_empty() {
                    body = body
                        .child(option(
                            "labels",
                            "tag",
                            "添加或移除标签",
                            Act::Toggle(Popup::ApplyLabel),
                            p,
                            cx,
                        ))
                        .child(option(
                            "folder-move",
                            "folder",
                            "移至文件夹",
                            Act::Toggle(Popup::MoveFolder),
                            p,
                            cx,
                        ))
                        .child(option(
                            "later",
                            "clock",
                            "稍后提醒",
                            Act::Toggle(Popup::Snooze),
                            p,
                            cx,
                        ))
                        .child(divider(p).my(px(4.)));
                    for (label, glyph, key) in [
                        ("标为已读", "read", "read"),
                        ("标为未读", "mail", "unread"),
                        ("加星标", "star", "star"),
                        ("移除星标", "star", "unstar"),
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
                    if !self.query.is_empty() {
                        let filters = query::forms::active_filters(&self.query);
                        for (title, filter) in [
                            ("有附件", "has:attachment"),
                            ("未读", "is:unread"),
                            ("最近 7 天", "newer_than:7d"),
                            ("发给我", "to:me"),
                        ] {
                            let active = filters.iter().any(|s| s == filter);
                            body = body.child(option(
                                filter,
                                if active { "checked" } else { "box" },
                                title,
                                Act::Chip(filter.into()),
                                p,
                                cx,
                            ));
                        }
                        body = body
                            .child(option(
                                "overview",
                                "spark",
                                "生成摘要",
                                Act::Ask(Assist::Overview),
                                p,
                                cx,
                            ))
                            .child(divider(p).my(px(4.)));
                    }
                    body = body
                        .child(option(
                            "select-page",
                            "check",
                            "选择本页",
                            Act::SelectPage,
                            p,
                            cx,
                        ))
                        .child(option(
                            "filter",
                            "tune",
                            "创建过滤器",
                            Act::Toggle(Popup::RuleMatch),
                            p,
                            cx,
                        ))
                        .child(option(
                            "from-disk",
                            "download",
                            "导入邮件",
                            Act::Import,
                            p,
                            cx,
                        ))
                        .child(option(
                            "keyboard",
                            "help",
                            "快捷键与搜索帮助",
                            Act::Toggle(Popup::Help),
                            p,
                            cx,
                        ));
                }
            }
            Popup::Stars => {
                let active = self
                    .page
                    .rows
                    .iter()
                    .find(|r| r.star_id == self.star_target && r.has(STAR))
                    .map(|r| r.star);
                let mut choices = row().flex_none().flex_wrap().gap(px(8.));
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
                            .gap(px(8.))
                            .w(px(186.))
                            .flex_none()
                            .h(px(32.))
                            .pl(px(10.))
                            .rounded(px(8.))
                            .when(active == Some(i as u8), |d| d.bg(rgb(p.selected)))
                            .hover(move |d| d.bg(rgb(p.hover)))
                            .child(div().size(px(16.)).child(star_symbol(i as u8, color)))
                            .child(text(name, 13., p.ink)),
                    );
                }
                body = body.gap(px(10.)).child(choices).child(
                    text("再次选择相同的星标即可移除。", 12., p.faint)
                        .line_height(px(18.))
                        .flex_none(),
                );
            }
            Popup::Schedule | Popup::Snooze | Popup::RowSnooze(_) => {
                let send = which == Popup::Schedule;
                let snooze = |delta| match which {
                    Popup::RowSnooze(tid) => Act::RowAction(tid, Box::new(Act::Snooze(delta))),
                    _ => Act::Snooze(delta),
                };
                let mut times = col().flex_none().gap(px(4.));
                let base = now();
                for (label, delta) in [("一小时后", 3600), ("明天此时", 86400), ("一周后", 604800)]
                {
                    times = times.child(
                        option(
                            label,
                            "clock",
                            label,
                            if send {
                                Act::SetSchedule(delta)
                            } else {
                                snooze(delta)
                            },
                            p,
                            cx,
                        )
                        .child(spacer())
                        .child(text(time_label(base + delta, true), 11.5, p.faint).flex_none()),
                    );
                }
                let date = self
                    .dialog_input("date")
                    .id("custom-date")
                    .tooltip(tooltip("本地时间 · YYYY-MM-DD HH:MM"));
                body = body
                    .gap(px(10.))
                    .child(times)
                    .child(self.dialog_field("自定义时间", date));
                confirm = Some(("确定", if send { Act::Send(true) } else { snooze(0) }));
            }
            Popup::Rule => {
                let choice = |title: &str, tag: &str, add: bool, cx: &mut Context<Self>| {
                    let values = if add {
                        &self.filter_changes.add
                    } else {
                        &self.filter_changes.remove
                    };
                    let active = values.iter().any(|v| v == tag);
                    click(
                        format!("rule-{add}-{tag}"),
                        Act::RuleAction(tag.into(), add),
                        cx,
                    )
                    .role(Role::CheckBox)
                    .aria_toggled(if active {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(px(7.))
                    .h(px(24.))
                    .child(check_box(active, false, p))
                    .child(text(title.to_owned(), 13., p.ink).truncate())
                };
                let mut operations = col().gap(px(6.)).flex_none();
                for (title, tag, add) in [
                    ("标为已读", "UNREAD", false),
                    ("加星标", "STARRED", true),
                    ("标为重要", "IMPORTANT", true),
                    ("归档", "INBOX", false),
                    ("移到回收站", "TRASH", true),
                ] {
                    operations = operations.child(
                        row()
                            .gap(px(8.))
                            .flex_none()
                            .child(choice(title, tag, add, cx).flex_1())
                            .when(tag == "IMPORTANT", |d| {
                                d.child(choice("不标为重要", "IMPORTANT", false, cx).flex_1())
                            })
                            .when(tag == "TRASH", |d| {
                                d.child(choice("不标为垃圾邮件", "SPAM", false, cx).flex_1())
                            }),
                    );
                }
                let mut labels = row().gap(px(8.)).flex_wrap().flex_none();
                for (uid, title) in &self.folders {
                    if !uid.starts_with("imap-folder:")
                        && (!self.gmail() || !uid.starts_with("local:"))
                    {
                        labels = labels.child(choice(title, uid, true, cx).max_w(px(160.)));
                    }
                }
                body = body
                    .gap(px(10.))
                    .child(
                        div()
                            .h(px(20.))
                            .flex_none()
                            .child(self.editors["rule"].clone()),
                    )
                    .child(operations)
                    .child(divider(p).my(px(4.)))
                    .child(
                        medium(
                            if self.gmail() {
                                "添加标签 · Gmail 最多一个"
                            } else {
                                "添加标签"
                            },
                            13.5,
                            p.ink,
                        )
                        .line_height(px(19.))
                        .flex_none(),
                    )
                    .child(labels);
                confirm = Some(("创建过滤器", Act::SaveRule));
            }
            Popup::Disconnect => {
                body = body
                    .child(text(
                        format!(
                            "将删除 {} 在本机保存的登录凭据。邮件缓存和本地草稿会保留。",
                            self.account()
                        ),
                        13.,
                        p.ink,
                    ))
                    .child(
                        row()
                            .justify_end()
                            .mt(px(8.))
                            .gap(px(6.))
                            .child(button("取消", Act::Close, p, cx))
                            .child(primary("断开", Act::Disconnect, p, cx).bg(rgb(p.bad))),
                    );
            }
            Popup::Unsubscribe => {
                if let Some(request) = &self.unsubscribe {
                    body = body.child(text(
                        "退订操作需要你确认。请核对收件人或链接的来源。",
                        12.5,
                        p.ink,
                    ));
                    if !request.address.is_empty() {
                        body = body
                            .child(divider(p))
                            .child(text(request.address.clone(), 12.5, p.muted))
                            .child(row().justify_end().child(primary(
                                "创建退订草稿",
                                Act::Unsubscribe(true),
                                p,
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
                let mut shortcuts = col().flex_none().gap(px(8.));
                for pair in [
                    [("⌘ N", "写邮件"), ("⌘ F", "搜索邮件")],
                    [("⌘ ↵", "发送邮件"), ("Esc", "关闭或返回")],
                    [("J / K", "移动光标"), ("O", "打开会话")],
                    [("X", "选择会话"), ("S", "切换星标")],
                    [("E", "归档"), ("R", "回复")],
                    [("A", "回复全部"), ("F", "转发")],
                ] {
                    let mut line = row().gap(px(12.)).flex_none();
                    for (keys, title) in pair {
                        line = line.child(
                            row()
                                .flex_1()
                                .min_w_0()
                                .justify_between()
                                .child(text(title, 13., p.ink))
                                .child(
                                    text(keys, 11.5, p.ink)
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(tint(p.ink, 0.05))
                                        .rounded(px(5.))
                                        .px(px(7.))
                                        .py(px(1.5)),
                                ),
                        );
                    }
                    shortcuts = shortcuts.child(line);
                }
                body = body
                    .gap(px(8.))
                    .child(shortcuts)
                    .child(divider(p).my(px(4.)))
                    .child(medium("试试这些搜索", 13.5, p.ink).flex_none());
                for q in [
                    "is:unread has:attachment",
                    "from:zhixia@example.test",
                    "subject:评审",
                    "label:工作 is:starred",
                    "newer_than:7d",
                    "in:anywhere",
                ] {
                    body = body.child(option(q, "search", q, Act::ChooseQuery(q.into()), p, cx));
                }
                body = body.child(
                    text(
                        "右键点击星标可以更换样式。按 C 写邮件，按 / 搜索。",
                        12.,
                        p.muted,
                    )
                    .py(px(2.))
                    .flex_none(),
                );
                for q in [
                    "{from:me to:me} newer_than:7d",
                    "subject:(发票 OR 报销) -in:trash",
                    "filename:pdf larger:100K",
                    "\"项目 AROUND 6 评审\"",
                ] {
                    body = body.child(option(q, "search", q, Act::ChooseQuery(q.into()), p, cx));
                }
            }
        }
        let surface = col()
            .w(px(width))
            .min_h_0()
            .bg(tint(
                p.sheet,
                0.98 * (1. - self.glass_level() as f32 * 0.0013),
            ))
            .border_1()
            .border_color(if self.settings.dark {
                rgba(0xdaeaff36)
            } else {
                rgba(0xffffffcc)
            })
            .occlude();
        let backdrop = click("backdrop", Act::Close, cx)
            .absolute()
            .inset_0()
            .cursor_default();
        let layer = row().absolute().inset_0().justify_center().occlude();
        if menu {
            let target = if which == Popup::Accounts {
                self.menu_anchor.dilate(px(1.))
            } else {
                self.menu_anchor
            };
            return layer.child(backdrop).child(
                anchored()
                    .attach(target, Anchor::BottomLeft)
                    .offset(point(px(0.), px(4.)))
                    .snap_to_window_with_margin(px(10.))
                    .child(
                        surface
                            .max_h((px(self.layout.height) * 0.72).min(px(560.)))
                            .rounded(px(12.))
                            .shadow_lg()
                            .child(body),
                    ),
            );
        }
        let sheet = surface
            .max_w(relative(0.96))
            .max_h(px(dialog_h))
            .when(matches!(which, Popup::Server | Popup::Help), |d| {
                d.h(px(dialog_h))
            })
            .rounded(px(16.))
            .shadow_xl()
            .child(
                row()
                    .h(px(46.))
                    .px(px(16.))
                    .flex_none()
                    .justify_between()
                    .child(medium(name, 15., p.ink))
                    .child(tool("sheet-close", "close", Act::Close, p, cx)),
            )
            .child(divider(p))
            .child(body)
            .when_some(confirm, |d, (label, action)| {
                d.child(
                    row()
                        .flex_none()
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .px(px(16.))
                        .py(px(11.))
                        .gap(px(8.))
                        .when(which == Popup::Schedule, |d| {
                            d.child(
                                text("退出期间到期的邮件将在下次启动后发送。", 11.5, p.faint)
                                    .min_w_0()
                                    .flex_1(),
                            )
                        })
                        .when(which != Popup::Schedule, |d| d.child(spacer()))
                        .child(button("取消", Act::Close, p, cx).px(px(12.)))
                        .child(primary(label, action, p, cx)),
                )
            })
            .when(matches!(which, Popup::Advanced | Popup::RuleMatch), |d| {
                d.child(
                    row()
                        .flex_none()
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .px(px(16.))
                        .py(px(11.))
                        .gap(px(8.))
                        .child(button("重置", Act::ResetAdvanced, p, cx).px(px(12.)))
                        .child(spacer())
                        .when(which == Popup::Advanced, |d| {
                            d.child(button("创建过滤器", Act::RuleFromForm, p, cx).px(px(12.)))
                                .child(primary("搜索", Act::Advanced, p, cx))
                        })
                        .when(which == Popup::RuleMatch, |d| {
                            d.child(primary("下一步", Act::RuleFromForm, p, cx))
                        }),
                )
            })
            .when(which == Popup::LabelEdit, |d| {
                d.child(
                    row()
                        .flex_none()
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .px(px(16.))
                        .py(px(11.))
                        .gap(px(8.))
                        .when(self.edit_label.is_some(), |r| {
                            r.child(
                                button("移除标签", Act::Toggle(Popup::RemoveLabel), p, cx)
                                    .text_color(rgb(p.bad)),
                            )
                        })
                        .child(spacer())
                        .child(button("取消", Act::Close, p, cx).px(px(12.)))
                        .child(primary(
                            if self.apply_label {
                                "创建并应用"
                            } else {
                                "保存"
                            },
                            Act::SaveLabel,
                            p,
                            cx,
                        )),
                )
            })
            .when(which == Popup::Help, |d| {
                d.child(
                    row()
                        .flex_none()
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .px(px(16.))
                        .py(px(11.))
                        .justify_end()
                        .child(primary("完成", Act::Close, p, cx)),
                )
            })
            .when(which == Popup::Server, |d| d.child(self.server_footer(cx)));
        layer
            .child(backdrop.bg(rgba(0x0b1f423b)))
            .child(sheet)
            .when(which == Popup::Server, |d| {
                d.when_some(self.server.options, |d, options| {
                    d.child(self.server_options(options, cx))
                })
            })
    }
}
