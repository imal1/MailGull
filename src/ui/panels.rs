use super::*;

fn box_section(title: &'static str, p: Palette) -> Div {
    col()
        .w_full()
        .flex_none()
        .gap(px(10.))
        .bg(tint(p.sheet, if p.sheet == 0xffffff { 0.65 } else { 0.79 }))
        .border_1()
        .border_color(rgb(p.border))
        .rounded(px(12.))
        .px(px(16.))
        .py(px(14.))
        .child(medium(title, 14.5, p.ink).line_height(px(20.)))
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
        .h(px(28.))
        .px(px(12.))
        .bg(rgb(p.chip))
        .rounded_full()
        .hover(move |d| d.bg(rgb(p.hover)))
        .child(text(label, 12., p.on_chip).font_weight(FontWeight::MEDIUM))
}
impl Mailbox {
    pub(super) fn input(&self, key: &str, height: f32) -> Div {
        let p = self.palette();
        div()
            .w_full()
            .min_w_0()
            .h(px(height))
            .px(px(10.))
            .text_size(px(13.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.subtle))
            .when(height > 50., |d| d.py(px(6.)))
            .child(self.editors[key].clone())
    }
    pub(super) fn field(&self, title: &'static str, key: &str, height: f32) -> Div {
        let p = self.palette();
        row()
            .gap(px(10.))
            .w_full()
            .flex_none()
            .child(text(title, 12.5, p.muted).w(px(82.)).flex_none())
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
            .gap(px(7.))
            .py(px(2.))
            .pr(px(8.))
            .role(Role::CheckBox)
            .aria_toggled(if yes { Toggled::True } else { Toggled::False })
            .child(check_box(yes, false, p))
            .child(text(label, 12.5, p.ink))
    }
    fn title_bar(&self, glyph: &'static str, title: &'static str, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let size = self.layout.title_size();
        self.layout
            .bar()
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(tint(p.sheet, 0.18))
            .child(
                tool("return", "back", Act::Close, p, cx)
                    .when(self.layout.width <= 960., |d| d.size(px(26.))),
            )
            .child(
                row()
                    .gap(px(6.))
                    .child(filled_icon(glyph, size * 1.1, p.blue))
                    .child(medium(title, size, p.ink).line_height(px(22.))),
            )
    }
    fn preference_switch(
        &self,
        label: &'static str,
        key: &'static str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette();
        click(key, Act::ToggleSetting(key), cx)
            .role(Role::Switch)
            .aria_label(label)
            .aria_toggled(if enabled {
                Toggled::True
            } else {
                Toggled::False
            })
            .flex()
            .items_center()
            .justify_between()
            .h(px(28.))
            .flex_none()
            .child(text(label, 13., p.ink).line_height(px(19.)))
            .child(
                row()
                    .w(px(36.))
                    .h(px(20.))
                    .rounded_full()
                    .px(px(2.))
                    .border_1()
                    .border_color(rgb(if enabled { p.blue } else { p.outline }))
                    .bg(rgb(if enabled { p.blue } else { p.chip }))
                    .when(enabled, |d| d.justify_end())
                    .child(
                        div()
                            .rounded_full()
                            .size(px(if enabled { 15. } else { 13. }))
                            .bg(rgb(if enabled { p.on_primary } else { p.outline })),
                    ),
            )
    }
    pub(super) fn glass_level(&self) -> u8 {
        self.glass_drag
            .or(self.settings.glass)
            .unwrap_or(64)
            .min(100)
    }
    fn glass_slider(&self, active: bool, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let level = self.glass_level();
        let width = (self.layout.width * 0.22).min(196.).round();
        let thumb = (width - 20.) * (level as f32 / 100.);
        let bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
        let value_at = {
            let bounds = bounds.clone();
            move |x: Pixels| {
                let b = bounds.get();
                let fraction =
                    (f32::from(x - b.left()) - 9.) / (f32::from(b.size.width) - 18.).max(1.);
                (fraction.clamp(0., 1.) * 100.).round() as u8
            }
        };
        let down = value_at.clone();
        let drag = value_at.clone();
        let release =
            move |app: &mut Self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>| {
                if app.glass_drag.is_some() {
                    app.perform(Act::Glass(value_at(e.position.x)), w, cx);
                    cx.stop_propagation();
                }
            };
        let track = row()
            .relative()
            .w_full()
            .h(px(5.))
            .rounded_full()
            .bg(rgb(if self.settings.dark {
                0x47474a
            } else {
                0xe6e6e6
            }))
            .child(
                div()
                    .h_full()
                    .w(px(thumb + 9.))
                    .rounded_full()
                    .bg(rgb(if active { p.blue } else { 0xaaaaaa })),
            )
            .child(
                div()
                    .absolute()
                    .left(px(thumb))
                    .w(px(18.))
                    .h(px(14.))
                    .rounded_full()
                    .bg(rgb(0xffffff))
                    .border_1()
                    .border_color(tint(p.outline, 0.18))
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(1.), rgba(0x00000012).into()).blur_radius(px(2.)),
                    ]),
            );
        let slider = row()
            .w(px(width))
            .h(px(16.))
            .px(px(1.))
            .child(track)
            .on_children_prepainted(move |items, _, _| {
                if let Some(frame) = items.first() {
                    bounds.set(*frame);
                }
            })
            .id("glass")
            .focusable()
            .tab_stop(true)
            .role(Role::Slider)
            .aria_label("玻璃通透度")
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(100.)
            .aria_numeric_value(level.into())
            .aria_numeric_value_step(1.)
            .aria_value(format!("{level}%"))
            .cursor_pointer()
            .rounded_full()
            .focus_visible(move |s| {
                s.shadow(vec![
                    BoxShadow::new(px(0.), px(0.), tint(p.focus, 0.7)).spread_radius(px(2.)),
                ])
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &MouseDownEvent, _, cx| {
                    app.glass_drag = Some(down(e.position.x));
                    // Let GPUI give the slider keyboard focus on mouse-down.
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |app, e: &MouseMoveEvent, _, cx| {
                if app.glass_drag.is_some() && e.pressed_button == Some(MouseButton::Left) {
                    app.glass_drag = Some(drag(e.position.x));
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(release.clone()))
            .on_mouse_up_out(MouseButton::Left, cx.listener(release))
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, w, cx| {
                let n = app.glass_level();
                let next = match e.keystroke.key.as_str() {
                    "left" | "down" => n.saturating_sub(1),
                    "right" | "up" => (n + 1).min(100),
                    "home" => 0,
                    "end" => 100,
                    _ => return,
                };
                app.perform(Act::Glass(next), w, cx);
                cx.stop_propagation();
                w.prevent_default();
            }));
        row()
            .h(px(28.))
            .gap(px(8.))
            .flex_none()
            .child(text("玻璃通透度", 13., p.ink).line_height(px(19.)))
            .child(spacer())
            .child(slider)
            .child(
                text(format!("{level}%"), 12.5, p.ink)
                    .w(px(32.))
                    .text_right(),
            )
    }
    pub(super) fn preferences(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let s = &self.settings;
        let page = if self.preference == Preference::Vacation && !self.gmail() {
            Preference::Appearance
        } else {
            self.preference
        };
        let mut tabs = row()
            .flex_none()
            .flex_wrap()
            .gap(px(6.))
            .px(px(16.))
            .py(px(7.))
            .border_b_1()
            .border_color(rgb(p.border));
        for (item, title) in [
            (Preference::Appearance, "外观与阅读"),
            (Preference::Accounts, "邮箱账号"),
            (Preference::Compose, "撰写与发送"),
            (Preference::Model, "本机模型"),
            (Preference::Filters, "过滤器"),
            (Preference::Updates, "版本与更新"),
            (Preference::Vacation, "外出自动回复"),
        ] {
            if item == Preference::Vacation && !self.gmail() {
                continue;
            }
            let active = page == item;
            let (bg, fg) = if active {
                (p.blue, p.on_primary)
            } else {
                (p.chip, p.on_chip)
            };
            tabs = tabs.child(
                click(title, Act::Preference(item), cx)
                    .role(Role::Tab)
                    .aria_selected(active)
                    .flex()
                    .items_center()
                    .flex_none()
                    .h(px(26.))
                    .px(px(11.))
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(bg))
                    .hover(move |d| d.bg(rgb(mix(bg, fg, 0.08))))
                    .child(text(title, 12., fg).font_weight(FontWeight::MEDIUM)),
            );
        }
        let mut main = col()
            .max_w(px(760.))
            .w_full()
            .gap(px(12.))
            .flex_none()
            .px(px(18.))
            .pt(px(16.))
            .pb(px(40.));
        let appearance = box_section("外观与阅读", p)
            .child(self.preference_switch("深色模式", "dark", s.dark, cx))
            .child(self.preference_switch("紧凑列表", "dense", s.compact, cx))
            .child(self.preference_switch("分栏阅读", "split", s.split, cx))
            .child(self.glass_slider(w.is_window_active(), cx))
            .child(self.preference_switch(
                "默认阻止远程图片",
                "block_remote",
                s.block_remote_images,
                cx,
            ))
            .child(self.preference_switch("桌面通知", "notify", s.notifications, cx))
            .child(
                row()
                    .justify_between()
                    .child(text("快捷键与搜索", 13., p.ink))
                    .child(row_button(
                        "preferences-help",
                        "查看快捷键",
                        Act::Toggle(Popup::Help),
                        p,
                        cx,
                    )),
            )
            .child(
                row()
                    .justify_between()
                    .child(text("搜索记录", 13., p.ink))
                    .child(row_button(
                        "clear-history",
                        "清除历史",
                        Act::ClearHistory,
                        p,
                        cx,
                    )),
            );
        let mut choices = col().flex_none();
        for (index, id) in self.directory.accounts.iter().enumerate() {
            let active = id == self.account();
            let (glyph, name) = if id == LOCAL {
                ("local", "本地邮箱")
            } else {
                ("account", id.as_str())
            };
            let action = if active {
                Act::Toggle(Popup::Accounts)
            } else {
                Act::Switch(id.clone())
            };
            choices = choices.child(
                overlay::option(
                    ("settings-account", index),
                    if active { "check" } else { glyph },
                    name.to_owned(),
                    action,
                    p,
                    cx,
                )
                .aria_selected(active)
                .when(active, |d| {
                    d.bg(rgb(p.selected)).tooltip(tooltip("切换账号"))
                })
                .child(spacer())
                .when(id == LOCAL, |d| d.child(text("本地", 12., p.faint)))
                .when(active && id != LOCAL, |d| {
                    if let Some(cfg) = s.mail.as_ref() {
                        d.child(
                            text(format!("{} + SMTP", cfg.receive.name()), 12., p.faint)
                                .flex_none(),
                        )
                    } else if self.gmail() {
                        d.child(text("Gmail API", 12., p.faint))
                    } else {
                        d
                    }
                }),
            );
        }
        let add_button = |id: &'static str, name: &'static str, action, cx: &mut Context<Self>| {
            click(id, action, cx)
                .flex()
                .items_center()
                .flex_none()
                .gap(px(5.))
                .h(px(28.))
                .px(px(12.))
                .rounded_full()
                .bg(rgb(p.blue))
                .hover(move |d| d.bg(rgb(mix(p.blue, p.on_primary, 0.07))))
                .child(icon("plus", 14.5, p.on_primary))
                .child(text(name, 12.5, p.on_primary).font_weight(FontWeight::MEDIUM))
        };
        let account = box_section("邮箱账号", p)
            .child(choices)
            .child(row().flex_wrap().gap(px(6.))
                .child(add_button("settings-add","添加邮箱",Act::Server(account::Action::New),cx))
                .when(oauth::google_client_id().is_some(), |d| {
                    d.child(button("使用 Google 登录", Act::Login, p, cx))
                })
                .child(row_button("settings-import","导入 EML / MBOX",Act::Import,p,cx))
                .when(s.mail.is_some(), |d| {
                    d.child(row_button("server-edit","服务器设置",Act::Server(account::Action::Edit),p,cx))
                })
                .when(self.remote(), |d| d.child(button("断开连接",Act::Toggle(Popup::Disconnect),p,cx).text_color(rgb(p.bad))))
            )
            .child(row().gap(px(8.)).flex_wrap()
                .child(text(if let Some(cfg) = &s.mail {
                    format!("{} · {}　{}　草稿、自定义标签和过滤器保存在本机。更改服务器或登录凭据时需要重新验证。",cfg.provider.name(),cfg.incoming.host,cfg.outgoing.host)
                } else { "邮件、搜索索引和排队任务保存在本机。".to_owned() },12.,p.faint)
                    .line_height(px(19.)).flex_1().min_w_0())
                .child(button("重建索引", Act::Rebuild,p,cx).h(px(24.)))
            );
        let field = |label: &'static str, input_h| {
            let container = col().min_w_0().flex_none().gap(px(4.)).child(
                text(label, 12.5, p.ink)
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(px(17.)),
            );
            let control = div()
                .h(px(input_h))
                .flex_none()
                .px(px(10.))
                .text_size(px(13.))
                .rounded(px(8.))
                .border_1()
                .border_color(tint(p.ink, 0.095))
                .bg(tint(p.sheet, 0.65));
            (container, control)
        };
        let address = {
            let (label, input) = field("我的地址", 32.);
            if self.account() == LOCAL {
                label.child(
                    input
                        .child(self.editors["identity"].clone())
                        .id("settings-identity")
                        .tooltip(tooltip("用于本地邮件的 from:me、to:me 和回复全部。")),
                )
            } else {
                label.child(
                    input
                        .flex()
                        .items_center()
                        .child(text(self.account().to_owned(), 13., p.ink).truncate()),
                )
            }
        };
        let (signature, signature_box) = field("邮件签名", 96.);
        let general = box_section("撰写与发送", p)
            .child(address)
            .child(
                col()
                    .gap(px(4.))
                    .flex_none()
                    .child(
                        text("撤销发送", 12.5, p.ink)
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(px(17.)),
                    )
                    .child(
                        click("undo-period", Act::ToggleSetting("undo"), cx)
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(10.))
                            .h(px(30.))
                            .rounded(px(8.))
                            .bg(tint(p.sheet, 0.65))
                            .border_1()
                            .border_color(tint(p.ink, 0.095))
                            .tooltip(tooltip("点击切换等待时长"))
                            .child(text(format!("{} 秒", self.undo_seconds), 13., p.ink))
                            .child(icon("chev", 13., p.ink)),
                    ),
            )
            .child(
                signature.child(
                    signature_box
                        .py(px(8.))
                        .child(self.editors["signature"].clone()),
                ),
            )
            .child(
                row()
                    .justify_end()
                    .child(primary("保存设置", Act::SaveConfig, p, cx)),
            );
        let (endpoint, endpoint_box) = field("服务地址", 32.);
        let (model_name, name_box) = field("模型名称", 32.);
        let mut model = box_section("本机模型", p)
            .child(text(
                "支持 OpenAI 兼容接口。仅允许回环地址。请确认所选服务在本机推理并且不会转发请求。",
                12., p.faint,
            ).line_height(px(19.)))
            .child(endpoint.child(endpoint_box.child(self.editors["endpoint"].clone())))
            .child(model_name.child(name_box.child(self.editors["model"].clone())))
            .child(row().child(row_button("model-load","获取模型列表",Act::Models,p,cx)
                .tooltip(tooltip("只读取模型列表，不包含邮件。"))));
        if !self.models.is_empty() {
            let mut choices = col()
                .id("model-list")
                .max_h(px(180.))
                .overflow_y_scroll()
                .gap(px(2.));
            for (i, name) in self.models.iter().enumerate() {
                choices = choices.child(
                    click(("select-model", i), Act::PickModel(name.clone()), cx)
                        .flex()
                        .items_center()
                        .h(px(28.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .flex_none()
                        .hover(move |d| d.bg(rgb(p.hover)))
                        .child(text(name.clone(), 12.5, p.blue).truncate()),
                );
            }
            model = model.child(choices);
        }
        model = model
            .child(
                self.toggle(
                    "我已确认该模型仅本机推理，允许它处理所选邮件",
                    "local",
                    self.local_confirm,
                    cx,
                )
                .h(px(24.)),
            )
            .when(self.model_more, |d| {
                d.child(self.field("访问密钥", "key", 32.))
                    .when(s.model_key_saved, |d| {
                        d.child(
                            row().justify_end().child(
                                button("删除已保存的密钥", Act::ForgetKey, p, cx)
                                    .text_color(rgb(p.bad)),
                            ),
                        )
                    })
                    .child(self.field("翻译为", "translation", 32.))
                    .child(self.toggle("流式显示生成内容", "stream", !s.disable_stream, cx))
            })
            .child(
                row()
                    .justify_between()
                    .child(
                        button(
                            if self.model_more {
                                "收起更多设置"
                            } else {
                                "更多设置"
                            },
                            Act::ToggleSetting("model-more"),
                            p,
                            cx,
                        )
                        .tooltip(tooltip("访问密钥、翻译语言和流式显示")),
                    )
                    .child(primary("保存设置", Act::SaveConfig, p, cx)),
            );
        let mut filters = box_section("过滤器", p)
            .child(row().child(add_button(
                "new-rule",
                "新建过滤器",
                Act::Toggle(Popup::RuleMatch),
                cx,
            )))
            .child(
                text(
                    if self.gmail() {
                        "规则同步到当前 Gmail 账号。"
                    } else if s.mail.is_some() {
                        "规则只在本机应用于新收信及导入的邮件。"
                    } else {
                        "规则应用于新导入的邮件。"
                    },
                    13.,
                    p.faint,
                )
                .line_height(px(22.)),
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
            .child(self.preference_switch(
                "启动时自动检查更新",
                "auto-update",
                !s.disable_auto_update,
                cx,
            ))
            .child(
                row()
                    .gap(px(8.))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(text("MailGull", 14., p.ink))
                            .child(text(
                                format!("v{} · {}", update::CURRENT, update::REPO),
                                12.,
                                p.faint,
                            )),
                    )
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
                    })
                    .child(
                        row_button(
                            "check-version",
                            if self.update.checking {
                                "正在检查…"
                            } else {
                                "检查更新"
                            },
                            Act::CheckUpdate,
                            p,
                            cx,
                        )
                        .tooltip(tooltip("检查 GitHub Release 最新发布包并自动校验安装。")),
                    ),
            )
            .when(
                self.update.installing || self.update.checking || !self.update.note.is_empty(),
                |d| {
                    d.child(text(
                        status_text,
                        12.5,
                        if self.update.error { p.bad } else { p.muted },
                    ))
                },
            )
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
                                    p,
                                    cx,
                                ))
                                .child(button("查看发布页", Act::OpenRelease, p, cx)),
                        ),
                )
            });
        main = match page {
            Preference::Appearance => main.child(appearance),
            Preference::Accounts => main.child(account),
            Preference::Compose => main.child(general),
            Preference::Model => main.child(model),
            Preference::Filters => main.child(filters),
            Preference::Updates => main.child(updates),
            Preference::Vacation => main,
        };
        if page == Preference::Vacation {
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
                    .child(self.field("开始时间", "vac_start", 32.))
                    .child(self.field("结束时间", "vac_end", 32.))
                    .child(self.field("主题", "vacation_title", 32.))
                    .child(self.field("自动回复", "vacation", 88.))
                    .child(
                        row()
                            .gap(px(8.))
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
            .child(self.title_bar("settings", "设置", cx).child(spacer()))
            .child(tabs)
            .child(
                col()
                    .id(("settings-body", page as usize))
                    .items_center()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(main),
            )
    }

    pub(super) fn empty_records(
        &self,
        glyph: &'static str,
        title: &'static str,
        description: &'static str,
    ) -> Div {
        let p = self.palette();
        col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .flex_none()
            .min_h(px((self.layout.height * 0.42).min(360.)))
            .pt(px(24.))
            .pb(px(32.))
            .px(px(16.))
            .child(icon(
                glyph,
                32.,
                if self.settings.dark { p.blue } else { 0x0066cc },
            ))
            .child(medium(title, 16., p.ink).line_height(px(22.)))
            .child(text(description, 13., p.muted).line_height(px(20.)))
    }
    pub(super) fn saved(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let drafts = self.screen == Screen::Drafts;
        let mut list = col()
            .id(if drafts { "saved-drafts" } else { "queued" })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if drafts {
            for (i, d) in self.drafts.iter().enumerate() {
                let to = if d.to.is_empty() {
                    "尚未填写收件人"
                } else {
                    &d.to
                };
                list = list.child(
                    click(format!("draft-{}", d.id), Act::OpenDraft(d.id.clone()), cx)
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(12.))
                        .h(px(54.))
                        .px(px(16.))
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .hover(move |d| d.bg(tint(p.icons, 0.055)))
                        .child(icon("draft", 17., p.ink))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(1.5))
                                .child(
                                    medium(
                                        if d.subject.is_empty() {
                                            "（无主题）".to_string()
                                        } else {
                                            d.subject.clone()
                                        },
                                        13.5,
                                        p.ink,
                                    )
                                    .line_height(px(18.))
                                    .truncate(),
                                )
                                .child(
                                    text(format!("{to} · {}", compact(&d.body, 48)), 12., p.faint)
                                        .line_height(px(16.))
                                        .truncate(),
                                ),
                        )
                        .when(!d.files.is_empty(), |d| {
                            d.child(icon("paperclip", 14.5, p.faint))
                        })
                        .child(
                            text(
                                time_label(d.updated, true)
                                    .trim_start_matches(
                                        &chrono::Local::now().format("%Y年").to_string(),
                                    )
                                    .to_owned(),
                                11.5,
                                p.faint,
                            )
                            .flex_none(),
                        )
                        .child(
                            row()
                                .gap(px(6.))
                                .flex_none()
                                .child(row_button(
                                    ("edit-draft", i),
                                    "继续编辑",
                                    Act::OpenDraft(d.id.clone()),
                                    p,
                                    cx,
                                ))
                                .child(tool(
                                    ("delete-draft", i),
                                    "trash",
                                    Act::ConfirmDiscard(d.id.clone()),
                                    p,
                                    cx,
                                )),
                        ),
                );
            }
        } else {
            for issue in &self.sync_issues {
                let failed = issue.status == "failed";
                list = list
                    .child(
                        row()
                            .gap(px(12.))
                            .px(px(16.))
                            .flex_none()
                            .py(px(10.))
                            .child(icon("queue", 17., p.ink))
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
                                    .gap(px(2.))
                                    .child(
                                        medium(
                                            format!("{}  {}", issue.subject, issue.to),
                                            13.5,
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
                                d.child(text(time_label(issue.due, true), 11.5, p.muted))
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
                    .px(px(16.))
                    .flex_none()
                    .py(px(10.))
                    .child(icon("queue", 17., p.ink))
                    .child(badge(status, tint, p.chip))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(medium(q.subject.clone(), 13.5, p.ink).truncate())
                            .child(text(q.to.clone(), 12., p.muted).truncate())
                            .when(!q.error.is_empty(), |d| {
                                d.child(text(q.error.clone(), 12., p.bad))
                            }),
                    )
                    .child(text(time_label(q.due, true), 11.5, p.muted));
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
            list = list.child(if drafts {
                self.empty_records("draft", "暂无草稿", "撰写的邮件会自动保存到这里。")
            } else {
                self.empty_records(
                    "queue",
                    "发件箱为空",
                    "定时邮件和待处理的同步任务会显示在这里。",
                )
            });
        } else if !drafts {
            list = list.child(
                text(
                    "定时邮件由这台 Mac 投递。休眠或退出期间到期的邮件，在恢复运行后处理。",
                    12.,
                    p.muted,
                )
                .px(px(16.))
                .py(px(10.)),
            );
        }
        let mut header = self
            .title_bar(
                if drafts { "draft" } else { "queue" },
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
        header = if drafts {
            header.child(
                click("write-now", Act::Compose, cx)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(5.))
                    .h(px(28.))
                    .px(px(12.))
                    .bg(rgb(p.blue))
                    .rounded_full()
                    .hover(move |d| d.bg(rgb(mix(p.blue, p.on_primary, 0.07))))
                    .child(icon("write", 14., p.on_primary))
                    .child(text("写邮件", 12.5, p.on_primary).font_weight(FontWeight::MEDIUM)),
            )
        } else {
            header.child(tool("refresh-queue", "sync", Act::Refresh, p, cx))
        };
        col().size_full().child(header).child(list)
    }
    pub(super) fn subscription_view(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let header = self.title_bar("mail", "订阅管理", cx).child(spacer());
        let mut list = col()
            .id("subscriptions")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0();
        if self.subscriptions.is_empty() {
            list = list.child(self.empty_records(
                "mail",
                "没有订阅邮件",
                "收到带退订选项的邮件后，发件人会显示在这里。",
            ));
        }
        for (i, sub) in self.subscriptions.iter().enumerate() {
            let term = format!("from:{} has:subscription", sub.address);
            let sender = click(("sub-open", i), Act::OpenMsg(sub.id), cx)
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(1.5))
                .tooltip(tooltip(format!(
                    "最新邮件 · {} · 共 {} 封",
                    time_label(sub.ts, true),
                    sub.count
                )))
                .child(
                    medium(display_name(&sub.sender).to_owned(), 13.5, p.ink)
                        .line_height(px(18.))
                        .truncate(),
                )
                .child(
                    text(sub.address.clone(), 12., p.faint)
                        .line_height(px(16.))
                        .truncate(),
                );
            list = list.child(
                row()
                    .gap(px(12.))
                    .px(px(16.))
                    .h(px(54.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex_none()
                    .child(self.sender_avatar(&sub.sender, 28.))
                    .child(sender)
                    .child(
                        click(("sub-count", i), Act::ChooseQuery(term), cx)
                            .px(px(9.))
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .hover(move |d| d.bg(rgb(p.hover)))
                            .child(text("查看邮件", 12., p.blue).font_weight(FontWeight::MEDIUM)),
                    )
                    .child(row_button(
                        ("sub-unsub", i),
                        "退订",
                        Act::ManageSubscription(sub.id),
                        p,
                        cx,
                    )),
            );
        }
        if !self.subscriptions.is_empty() {
            list = list.child(row().px(px(16.)).py(px(10.)).gap(px(10.)).flex_none()
                .child(text(format!("共 {} 个发件人。按订阅数量排序，点击发件人查看最新邮件。退订前会请你确认。",self.subscriptions.len()),12.,p.muted).flex_1())
                .child(button("查看全部订阅邮件",Act::ChooseQuery("has:subscription".into()),p,cx)));
        }
        col().size_full().child(header).child(list)
    }
    pub(super) fn inbox_ai(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let mut main = col()
            .id("assistant-inbox")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        let mut title = self.title_bar("spark", "AI Inbox", cx).child(spacer());
        if !self.settings.model_local_confirmed {
            main = main.p_0().child(
                self.empty_records(
                    "spark",
                    "本机模型尚未启用",
                    "启用后可以根据收件箱邮件整理待办。",
                )
                .pb(px(24.))
                .child(row_button(
                    "configure-model",
                    "本机模型设置",
                    Act::Preference(Preference::Model),
                    p,
                    cx,
                )),
            );
        } else {
            title = title.child(tool(
                "refresh-inbox-ai",
                "refresh",
                Act::Ask(Assist::Inbox),
                p,
                cx,
            ));
            if self.ai.loading || self.ai.error {
                main = main.child(self.answer(cx).m(px(12.)));
            }
            if !self.ai.loading && !self.ai.error && self.ai.items.is_empty() {
                main = main.p_0().child(self.empty_records(
                    "spark",
                    "暂无待办",
                    "可整理的收件箱邮件会显示在这里。",
                ));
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
                let mut block = col().flex_none().child(
                    text(
                        if todo {
                            "本机模型 · 优先处理"
                        } else {
                            "本机模型 · 主题动态"
                        },
                        12.,
                        p.faint,
                    )
                    .px(px(16.))
                    .py(px(8.))
                    .line_height(px(18.))
                    .flex_none(),
                );
                for item in items {
                    let done = self.done.contains(&item.id) && todo;
                    let status = if done {
                        "已完成 · 恢复待办"
                    } else if item.priority == 1 {
                        "优先 · 标记为完成"
                    } else {
                        "待办 · 标记为完成"
                    };
                    block = block.child(
                        row()
                            .gap(px(12.))
                            .px(px(16.))
                            .py(px(10.))
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .flex_none()
                            .when(todo, |d| {
                                d.child(
                                    click(("done", item.id as u64), Act::Done(item.id), cx)
                                        .role(Role::CheckBox)
                                        .aria_label(format!("{} · {status}", item.title))
                                        .aria_toggled(if done {
                                            Toggled::True
                                        } else {
                                            Toggled::False
                                        })
                                        .tooltip(tooltip(status))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_none()
                                        .size(px(15.))
                                        .rounded(px(3.5))
                                        .hover(move |d| d.bg(rgb(p.hover)))
                                        .child(check_box(done, false, p)),
                                )
                            })
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(1.5))
                                    .child(
                                        medium(
                                            item.title.clone(),
                                            13.5,
                                            if done { p.faint } else { p.ink },
                                        )
                                        .line_height(px(18.))
                                        .when(done, |d| d.line_through()),
                                    )
                                    .child(
                                        text(item.detail.clone(), 12., p.faint)
                                            .line_height(px(17.)),
                                    ),
                            )
                            .child(row_button(
                                format!("go-{todo}-{}", item.id),
                                "查看邮件",
                                Act::OpenMsg(item.id),
                                p,
                                cx,
                            )),
                    );
                }
                main = main.child(block);
            }
        }
        title = title.child(tool(
            "model-settings",
            "settings",
            Act::Preference(Preference::Model),
            p,
            cx,
        ));
        col().size_full().child(title).child(main)
    }
}
