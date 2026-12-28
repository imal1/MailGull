use super::*;

fn box_section(title: &'static str, p: Palette) -> Div {
    col()
        .w_full()
        .flex_none()
        .gap(px(12.))
        .border_1()
        .border_color(rgb(p.border))
        .rounded(px(16.))
        .p(px(20.))
        .child(medium(title, 16., p.ink).mb(px(1.)))
}
fn row_button(
    id: impl Into<ElementId>,
    label: &'static str,
    action: Act,
    p: Palette,
    cx: &mut Context<Mailbox>,
) -> Stateful<Div> {
    click(id, action, cx)
        .flex()
        .items_center()
        .h(px(34.))
        .px(px(13.))
        .rounded_full()
        .hover(move |d| d.bg(rgb(p.hover)))
        .child(medium(label, 13., p.blue))
}
impl Mailbox {
    pub(super) fn input(&self, key: &str, height: f32) -> Div {
        let p = self.palette();
        div()
            .w_full()
            .min_w_0()
            .h(px(height))
            .px(px(11.))
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.subtle))
            .when(height > 50., |d| d.py(px(6.)))
            .child(self.editors[key].clone())
    }
    pub(super) fn field(&self, title: &'static str, key: &str, height: f32) -> Div {
        let p = self.palette();
        row()
            .gap(px(12.))
            .w_full()
            .flex_none()
            .child(text(title, 13., p.muted).w(px(92.)).flex_none())
            .child(self.input(key, height))
    }
    pub(super) fn toggle(
        &self,
        label: impl Into<SharedString>,
        key: &'static str,
        yes: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette();
        click(key, Act::ToggleSetting(key), cx)
            .flex()
            .items_center()
            .flex_none()
            .gap(px(9.))
            .py(px(4.))
            .pr(px(10.))
            .child(icon(
                if yes { "checked" } else { "box" },
                18.,
                if yes { p.blue } else { p.faint },
            ))
            .child(text(label, 13., p.ink))
    }
    fn title_bar(&self, glyph: &'static str, title: &'static str, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        row()
            .h(px(62.))
            .px(px(20.))
            .gap(px(13.))
            .border_b_1()
            .border_color(rgb(p.border))
            .flex_none()
            .child(tool("return", "back", Act::Close, p, cx))
            .child(icon(glyph, 20., p.blue))
            .child(medium(title, 19., p.ink))
    }
    pub(super) fn preferences(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let s = &self.settings;
        let mut main = col()
            .max_w(px(870.))
            .w_full()
            .gap(px(16.))
            .flex_none()
            .p(px(22.));
        let account = box_section("邮箱与本机数据", p)
            .child(
                row()
                    .gap(px(12.))
                    .child(avatar(self.account(), 33.))
                    .child(medium(
                        match self.account() {
                            LOCAL => "本地邮箱".into(),
                            a => a.to_string(),
                        },
                        14.,
                        p.ink,
                    ))
                    .child(spacer())
                    .child(button("切换账号", Act::Toggle(Popup::Accounts), p, cx))
                    .when_some(s.mail.as_ref(), |d, cfg| {
                        d.child(badge(
                            format!("{} + SMTP", cfg.receive.name()),
                            p.blue,
                            p.chip,
                        ))
                    })
                    .when(self.remote(), |d| {
                        d.child(
                            button("断开连接", Act::Toggle(Popup::Disconnect), p, cx)
                                .text_color(rgb(p.bad)),
                        )
                    }),
            )
            .when_some(s.mail.as_ref(), |d, cfg| {
                d.child(
                    row()
                        .flex_wrap()
                        .gap(px(5.))
                        .child(
                            text(
                                format!(
                                    "{} · {}　{}",
                                    cfg.provider.name(),
                                    cfg.incoming.host,
                                    cfg.outgoing.host
                                ),
                                12.5,
                                p.muted,
                            )
                            .truncate(),
                        )
                        .child(spacer())
                        .child(
                            button("服务器设置", Act::Server(account::Action::Edit), p, cx)
                                .bg(rgb(p.chip)),
                        ),
                )
            })
            .child(text(
                if s.mail.is_some() {
                    "草稿、自定义标签和过滤器保存在本机。更改服务器或登录凭据时需要重新验证。"
                } else {
                    "邮件、搜索索引和排队任务保存在本机。"
                },
                12.5,
                p.muted,
            ))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        button("添加邮箱", Act::Server(account::Action::New), p, cx)
                            .bg(rgb(p.chip)),
                    )
                    .when(oauth::google_client_id().is_some(), |d| {
                        d.child(button("使用 Google 登录", Act::Login, p, cx))
                    }),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(button("导入 EML / MBOX", Act::Import, p, cx))
                    .child(button("重建索引", Act::Rebuild, p, cx))
                    .child(button("清除搜索历史", Act::ClearHistory, p, cx))
                    .child(button("快捷键", Act::Toggle(Popup::Help), p, cx)),
            );
        let general = box_section("阅读与撰写", p)
            .child(
                row()
                    .flex_wrap()
                    .gap(px(18.))
                    .child(self.toggle("深色模式", "dark", s.dark, cx))
                    .child(self.toggle("紧凑列表", "dense", s.compact, cx))
                    .child(self.toggle("阅读窗格", "split", s.split, cx))
                    .child(self.toggle("桌面通知", "notify", s.notifications, cx)),
            )
            .child(
                row()
                    .gap(px(12.))
                    .child(text("撤销发送", 13., p.muted).w(px(92.)))
                    .child(
                        click("undo-period", Act::ToggleSetting("undo"), cx)
                            .flex()
                            .items_center()
                            .px(px(13.))
                            .h(px(34.))
                            .gap(px(12.))
                            .rounded(px(9.))
                            .bg(rgb(p.chip))
                            .child(medium(format!("{} 秒", self.undo_seconds), 13., p.blue))
                            .child(icon("chev", 14., p.blue)),
                    )
                    .child(text("点击切换等待时长", 12., p.muted)),
            )
            .when(self.account() == LOCAL, |d| {
                d.child(self.field("我的地址", "identity", 38.)).child(text(
                    "用于本地邮件的 from:me、to:me 和回复全部。",
                    12.,
                    p.muted,
                ))
            })
            .child(self.field("邮件签名", "signature", 85.));
        let mut model = box_section("本机模型", p)
            .child(text(
                "支持 OpenAI 兼容接口。仅允许回环地址。请确认所选服务在本机推理并且不会转发请求。",
                12.5,
                p.muted,
            ))
            .child(self.field("服务地址", "endpoint", 38.))
            .child(self.field("模型名称", "model", 38.))
            .child(self.field("访问密钥", "key", 38.))
            .when(s.model_key_saved, |d| {
                d.child(row().justify_end().child(
                    button("删除已保存的密钥", Act::ForgetKey, p, cx).text_color(rgb(p.bad)),
                ))
            })
            .child(self.field("翻译为", "translation", 38.))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(7.))
                    .child(button("获取模型列表", Act::Models, p, cx).bg(rgb(p.chip)))
                    .child(text("只读取模型列表，不包含邮件。", 12., p.muted)),
            );
        if !self.models.is_empty() {
            let mut choices = col()
                .id("model-list")
                .max_h(px(210.))
                .overflow_y_scroll()
                .gap(px(3.));
            for (i, name) in self.models.iter().enumerate() {
                choices = choices.child(
                    click(("select-model", i), Act::PickModel(name.clone()), cx)
                        .flex()
                        .items_center()
                        .h(px(33.))
                        .px(px(9.))
                        .rounded(px(8.))
                        .flex_none()
                        .hover(move |d| d.bg(rgb(p.hover)))
                        .child(text(name.clone(), 13., p.blue).truncate()),
                );
            }
            model = model.child(choices);
        }
        model = model
            .child(self.toggle("流式显示生成内容", "stream", !s.disable_stream, cx))
            .child(self.toggle(
                "我已确认该模型仅本机推理，允许它处理所选邮件",
                "local",
                self.local_confirm,
                cx,
            ));
        let mut filters = box_section("过滤器", p).child(
            row()
                .flex_wrap()
                .gap(px(9.))
                .child(button("新建过滤器", Act::Toggle(Popup::Rule), p, cx).bg(rgb(p.chip)))
                .child(text(
                    if self.gmail() {
                        "规则同步到当前 Gmail 账号。"
                    } else if s.mail.is_some() {
                        "规则只在本机应用于新收信及导入的邮件。"
                    } else {
                        "自动应用于新导入的本地邮件。"
                    },
                    12.,
                    p.muted,
                )),
        );
        for rule in &s.filters {
            let labels = |v: &[String]| {
                v.iter()
                    .map(|tag| {
                        self.folders
                            .iter()
                            .find(|(k, _)| k == tag)
                            .map_or(tag.as_str(), |(_, n)| n.as_str())
                    })
                    .collect::<Vec<_>>()
                    .join(" · ")
            };
            let mut details = vec![];
            if !rule.forward.is_empty() {
                details.push(format!("转发给 {}", rule.forward));
            }
            if !rule.changes.add.is_empty() {
                details.push(format!("添加 {}", labels(&rule.changes.add)));
            }
            if !rule.changes.remove.is_empty() {
                details.push(format!("移除 {}", labels(&rule.changes.remove)));
            }
            filters = filters.child(divider(p)).child(
                row()
                    .gap(px(12.))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(medium(rule.query.clone(), 13., p.ink))
                            .child(text(details.join("　"), 12., p.muted)),
                    )
                    .child(row_button(
                        format!("remove-{}", rule.id),
                        "移除",
                        Act::ConfirmRemoveRule(rule.id.clone()),
                        p,
                        cx,
                    )),
            );
        }
        let status_text = if self.update.installing {
            if let Some(pct) = self
                .update
                .downloaded
                .saturating_mul(100)
                .checked_div(self.update.total)
            {
                let pct = pct.min(100);
                if pct >= 100 {
                    "正在校验 SHA-256 与应用签名，准备重启更新…".into()
                } else {
                    format!("正在下载更新（{pct}%）…")
                }
            } else {
                "正在下载并校验更新…".into()
            }
        } else if self.update.checking {
            "正在检查 GitHub Release…".into()
        } else if !self.update.note.is_empty() {
            self.update.note.clone()
        } else {
            "检查 GitHub Release 最新发布包并自动校验安装。".into()
        };
        let updates = box_section("版本与更新", p)
            .child(
                row()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(medium(format!("MailGull v{}", update::CURRENT), 14., p.ink))
                    .child(badge(update::REPO, p.muted, p.chip))
                    .when(!self.update.latest.is_empty(), |d| {
                        d.child(badge(
                            format!("最新 {}", self.update.latest),
                            if self.update.available.is_some() {
                                p.blue
                            } else {
                                p.positive
                            },
                            p.chip,
                        ))
                    }),
            )
            .child(text(
                status_text,
                12.5,
                if self.update.error { p.bad } else { p.muted },
            ))
            .when_some(self.update.available.as_ref(), |d, rel| {
                d.child(
                    col()
                        .gap(px(8.))
                        .p(px(12.))
                        .rounded(px(12.))
                        .bg(rgb(p.subtle))
                        .border_1()
                        .border_color(rgb(p.border))
                        .child(
                            row()
                                .gap(px(8.))
                                .child(medium(rel.name.clone(), 13.5, p.ink))
                                .child(text(
                                    format!("{:.2} MB", rel.asset_size as f64 / 1_000_000.0),
                                    12.,
                                    p.muted,
                                )),
                        )
                        .when(!rel.notes.is_empty(), |c| {
                            c.child(text(rel.notes.clone(), 12.5, p.muted))
                        })
                        .child(
                            row()
                                .flex_wrap()
                                .gap(px(8.))
                                .child(primary(
                                    if self.update.installing {
                                        "正在更新…"
                                    } else {
                                        "下载并自动更新"
                                    },
                                    Act::InstallUpdate,
                                    cx,
                                ))
                                .child(button("查看发布页", Act::OpenRelease, p, cx)),
                        ),
                )
            })
            .child(
                row()
                    .flex_wrap()
                    .gap(px(12.))
                    .child(
                        button(
                            if self.update.checking {
                                "正在检查…"
                            } else {
                                "检查更新"
                            },
                            Act::CheckUpdate,
                            p,
                            cx,
                        )
                        .bg(rgb(p.chip)),
                    )
                    .child(self.toggle(
                        "启动时自动检查更新",
                        "auto-update",
                        !s.disable_auto_update,
                        cx,
                    )),
            );
        main = main
            .child(account)
            .child(general)
            .child(model)
            .child(filters)
            .child(updates);
        if self.gmail() {
            main = main.child(
                box_section("外出自动回复", p)
                    .child(
                        row()
                            .flex_wrap()
                            .gap(px(15.))
                            .child(self.toggle(
                                "启用 Gmail 自动回复",
                                "away",
                                self.away_form.enable_auto_reply,
                                cx,
                            ))
                            .child(self.toggle(
                                "仅发给联系人",
                                "away-contacts",
                                self.away_form.restrict_to_contacts,
                                cx,
                            ))
                            .when(
                                self.away_form.restrict_to_domain
                                    || !self.account().ends_with("@gmail.com"),
                                |d| {
                                    d.child(self.toggle(
                                        "仅限组织内",
                                        "away-domain",
                                        self.away_form.restrict_to_domain,
                                        cx,
                                    ))
                                },
                            ),
                    )
                    .child(self.field("开始时间", "vac_start", 38.))
                    .child(self.field("结束时间", "vac_end", 38.))
                    .child(self.field("主题", "vacation_title", 38.))
                    .child(self.field("自动回复", "vacation", 105.))
                    .child(
                        row()
                            .gap(px(10.))
                            .flex_wrap()
                            .child(button("应用到 Gmail", Act::Vacation, p, cx).bg(rgb(p.chip)))
                            .child(text(
                                "启用后 Gmail 会按上述条件自动回复来信。",
                                12.,
                                p.muted,
                            )),
                    ),
            );
        }
        col()
            .size_full()
            .child(
                self.title_bar("settings", "设置", cx)
                    .child(spacer())
                    .child(primary("保存设置", Act::SaveConfig, cx)),
            )
            .child(
                col()
                    .id("settings-body")
                    .items_center()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(main),
            )
    }

    pub(super) fn saved(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let drafts = self.screen == Screen::Drafts;
        let mut list = col()
            .id(if drafts { "saved-drafts" } else { "queued" })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .py(px(11.))
            .px(px(23.));
        if drafts {
            for d in &self.drafts {
                list = list
                    .child(
                        click(format!("draft-{}", d.id), Act::OpenDraft(d.id.clone()), cx)
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(15.))
                            .h(px(71.))
                            .px(px(12.))
                            .rounded(px(10.))
                            .hover(move |d| d.bg(rgb(p.hover)))
                            .child(badge("草稿", p.bad, p.chip))
                            .child(
                                text(
                                    if d.to.is_empty() {
                                        "未填收件人".to_string()
                                    } else {
                                        d.to.clone()
                                    },
                                    13.,
                                    p.muted,
                                )
                                .w(px(145.))
                                .truncate(),
                            )
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(4.))
                                    .child(
                                        medium(
                                            if d.subject.is_empty() {
                                                "（无主题）".to_string()
                                            } else {
                                                d.subject.clone()
                                            },
                                            14.,
                                            p.ink,
                                        )
                                        .truncate(),
                                    )
                                    .child(text(compact(&d.body, 90), 12., p.muted).truncate()),
                            )
                            .when(!d.files.is_empty(), |d| {
                                d.child(icon("paperclip", 16., p.faint))
                            })
                            .child(text(time_label(d.updated, false), 12., p.muted)),
                    )
                    .child(divider(p));
            }
        } else {
            list = list.child(
                text(
                    "定时邮件由这台 Mac 投递。休眠或退出期间到期的邮件，在恢复运行后处理。",
                    13.,
                    p.muted,
                )
                .py(px(12.)),
            );
            for issue in &self.sync_issues {
                let failed = issue.status == "failed";
                list = list
                    .child(
                        row()
                            .gap(px(12.))
                            .flex_none()
                            .py(px(12.))
                            .child(badge(
                                if failed {
                                    "同步失败"
                                } else {
                                    "等待重试"
                                },
                                p.bad,
                                p.chip,
                            ))
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(4.))
                                    .child(
                                        medium(
                                            format!("{}  {}", issue.subject, issue.to),
                                            14.,
                                            p.ink,
                                        )
                                        .truncate(),
                                    )
                                    .child(text(issue.error.clone(), 12., p.bad)),
                            )
                            .when(failed, |d| {
                                d.child(row_button(
                                    ("sync-retry", issue.id as u64),
                                    "重试同步",
                                    Act::Retry(issue.id),
                                    p,
                                    cx,
                                ))
                            })
                            .when(!failed, |d| {
                                d.child(text(time_label(issue.due, true), 12., p.muted))
                            })
                            .when(
                                self.settings.mail.is_some() && issue.status != "running",
                                |d| {
                                    d.child(row_button(
                                        ("keep-local", issue.id as u64),
                                        "仅保留本机",
                                        Act::Toggle(Popup::KeepLocal(issue.id)),
                                        p,
                                        cx,
                                    ))
                                },
                            ),
                    )
                    .child(divider(p));
            }
            for q in &self.queue {
                let (status, tint) = match q.status.as_str() {
                    "verify" => ("待核实", p.bad),
                    "failed" => ("失败", p.bad),
                    "running" => ("投递中", p.blue),
                    "delivered" => ("已投递，待保存", p.positive),
                    "offline" => ("等待联网", p.muted),
                    _ if q.due < now() => ("等待恢复", p.muted),
                    _ => ("已排队", p.positive),
                };
                let mut line = row()
                    .gap(px(12.))
                    .flex_none()
                    .py(px(13.))
                    .child(badge(status, tint, p.chip))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(medium(q.subject.clone(), 14., p.ink).truncate())
                            .child(text(q.to.clone(), 13., p.muted).truncate())
                            .when(!q.error.is_empty(), |d| {
                                d.child(text(q.error.clone(), 12., p.bad))
                            }),
                    )
                    .child(text(time_label(q.due, true), 12., p.muted));
                if q.status == "verify" {
                    line = line.child(row_button(
                        ("verify", q.id as u64),
                        "核实投递",
                        Act::Verify(q.id),
                        p,
                        cx,
                    ));
                }
                if q.status == "failed" {
                    line = line.child(row_button(
                        ("retry", q.id as u64),
                        "重试",
                        Act::Retry(q.id),
                        p,
                        cx,
                    ));
                }
                if matches!(q.status.as_str(), "pending" | "failed" | "offline") {
                    line = line.child(row_button(
                        ("undo", q.id as u64),
                        "撤销并编辑",
                        Act::UndoSend(q.id),
                        p,
                        cx,
                    ));
                }
                list = list.child(line).child(divider(p));
            }
        }
        if if drafts {
            self.drafts.is_empty()
        } else {
            self.queue.is_empty() && self.sync_issues.is_empty()
        } {
            list = list.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(15.))
                    .child(icon(if drafts { "draft" } else { "sent" }, 40., p.faint))
                    .child(text(
                        if drafts {
                            "本机没有未完成的草稿"
                        } else {
                            "没有等待投递的邮件"
                        },
                        15.,
                        p.muted,
                    ))
                    .child(button("写一封邮件", Act::Compose, p, cx)),
            );
        }
        let mut header = self
            .title_bar(
                if drafts { "draft" } else { "sent" },
                if drafts { "草稿" } else { "发件箱" },
                cx,
            )
            .child(spacer());
        if drafts && self.remote_flags() {
            header = header.child(button(
                if self.gmail() {
                    "查看 Gmail 草稿"
                } else {
                    "查看服务器草稿"
                },
                Act::Nav("in:draft".into()),
                p,
                cx,
            ));
        }
        col().size_full().child(header).child(list)
    }
    pub(super) fn subscription_view(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let header = self
            .title_bar("mail", "订阅管理", cx)
            .child(badge(
                format!("{} 个发件人", self.subscriptions.len()),
                p.muted,
                p.chip,
            ))
            .child(spacer())
            .child(button(
                "查看全部订阅邮件",
                Act::ChooseQuery("has:subscription".into()),
                p,
                cx,
            ));
        let mut list=col().id("subscriptions").overflow_y_scroll().flex_1().min_h_0().p(px(22.)).gap(px(6.))
            .child(text("按订阅邮件数量排序，退订方式取自最新一封邮件。不会自动访问外部网站或发送邮件。",13.,p.muted).mb(px(15.)));
        if self.subscriptions.is_empty() {
            list = list.child(text("这个邮箱还没有包含退订信息的邮件。", 14., p.muted).mt(px(23.)));
        }
        for (i, sub) in self.subscriptions.iter().enumerate() {
            let term = format!("from:{} has:subscription", sub.address);
            let sender = col()
                .min_w_0()
                .flex_1()
                .gap(px(5.))
                .child(medium(display_name(&sub.sender).to_owned(), 14., p.ink).truncate())
                .child(text(sub.address.clone(), 12., p.muted).truncate());
            list = list
                .child(
                    row()
                        .gap(px(13.))
                        .py(px(10.))
                        .flex_none()
                        .child(avatar(&sub.sender, 37.))
                        .child(sender)
                        .child(text(time_label(sub.ts, false), 12., p.muted))
                        .child(
                            click(("sub-count", i), Act::ChooseQuery(term), cx)
                                .p(px(8.))
                                .child(badge(format!("{} 封", sub.count), p.blue, p.chip)),
                        )
                        .child(row_button(
                            ("sub-open", i),
                            "最新邮件",
                            Act::OpenMsg(sub.id),
                            p,
                            cx,
                        ))
                        .child(
                            row_button(
                                ("sub-unsub", i),
                                "退订方式",
                                Act::ManageSubscription(sub.id),
                                p,
                                cx,
                            )
                            .bg(rgb(p.subtle)),
                        ),
                )
                .child(divider(p));
        }
        col().size_full().child(header).child(list)
    }
    pub(super) fn inbox_ai(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let mut main = col()
            .id("assistant-inbox")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(23.))
            .gap(px(13.));
        let mut title = self.title_bar("spark", "AI Inbox", cx).child(spacer());
        if !self.settings.model_local_confirmed {
            main=main.child(col().flex_1().items_center().justify_center().gap(px(16.)).child(icon("spark",36.,p.accent))
                .child(medium("用本机模型整理收件箱",20.,p.ink))
                .child(text("从最近的邮件中整理待办与主题动态。请先在设置中确认模型不会将邮件转发到云端。",13.,p.muted))
                .child(primary("配置本机模型",Act::Screen(Screen::Settings),cx)));
        } else {
            title = title.child(button("重新整理", Act::Ask(Assist::Inbox), p, cx));
            if self.ai.loading || self.ai.error {
                main = main.child(self.answer(cx));
            }
            if !self.ai.loading && !self.ai.error && self.ai.items.is_empty() {
                main = main.child(text("最近的邮件里没有可提取的事项。", 14., p.muted));
            }
            for todo in [true, false] {
                let mut items = self
                    .ai
                    .items
                    .iter()
                    .filter(|i| i.todo == todo)
                    .collect::<Vec<_>>();
                if items.is_empty() {
                    continue;
                }
                items.sort_by_key(|i| (self.done.contains(&i.id), i.priority));
                let mut block = box_section(if todo { "优先处理" } else { "主题动态" }, p);
                for item in items {
                    let done = self.done.contains(&item.id) && todo;
                    block = block.child(
                        row()
                            .gap(px(13.))
                            .py(px(6.))
                            .flex_none()
                            .when(todo, |d| {
                                d.child(tool(
                                    ("done", item.id as u64),
                                    if done { "checked" } else { "box" },
                                    Act::Done(item.id),
                                    p,
                                    cx,
                                ))
                            })
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(5.))
                                    .child(medium(
                                        item.title.clone(),
                                        14.,
                                        if done { p.faint } else { p.ink },
                                    ))
                                    .child(text(item.detail.clone(), 13., p.muted)),
                            )
                            .when(todo, |d| {
                                d.child(badge(
                                    if done {
                                        "已完成"
                                    } else if item.priority == 1 {
                                        "优先"
                                    } else {
                                        "待办"
                                    },
                                    if done { p.positive } else { p.accent },
                                    p.chip,
                                ))
                            })
                            .child(row_button(
                                format!("go-{todo}-{}", item.id),
                                "查看原件",
                                Act::OpenMsg(item.id),
                                p,
                                cx,
                            )),
                    );
                }
                main = main.child(block);
            }
        }
        col().size_full().child(title).child(main)
    }
}
