use super::*;

// Two 18pt lines and a 17pt preview, plus 16pt vertical padding,
// two 2pt gaps and a 1pt separator.
const SPLIT_LINE: f32 = 18.;
const SPLIT_PREVIEW: f32 = 17.;
const SPLIT_ROW: f32 = 21. + 2. * SPLIT_LINE + SPLIT_PREVIEW;

#[derive(Clone, Copy)]
pub(super) struct Metrics {
    pub width: f32,
    pub height: f32,
    radius: f32,
    side: f32,
    pub top: f32,
    pub search_x: f32,
    pub search_w: f32,
    pub suggestions_w: f32,
    smart_x: f32,
    smart_w: f32,
    controls: [f32; 3],
    control: f32,
    profile: f32,
}

impl Metrics {
    const EDGE: f32 = 1.;
    pub(super) const SEARCH_H: f32 = 34.;

    pub(super) fn for_window(window: &Window, collapsed: bool) -> Self {
        Self::new(
            window.viewport_size(),
            collapsed,
            window.is_fullscreen() || window.is_maximized(),
        )
    }

    fn new(viewport: Size<Pixels>, collapsed: bool, full: bool) -> Self {
        let width = f32::from(viewport.width);
        let height = f32::from(viewport.height);
        let side = if collapsed {
            68.
        } else if width <= 900. {
            170.
        } else if width <= 1080. {
            188.
        } else {
            (width * 0.165).clamp(204., 230.).round()
        };
        let (gap, left, right) = if width <= 900. {
            (4., 7., 12.)
        } else if width <= 1080. {
            (7., 8., 13.)
        } else {
            (11., 10., 18.)
        };
        let control = if width <= 900. { 26. } else { 28. };
        let profile = control;
        let top = if height <= 720. { 54. } else { 62. };
        let smart_w = if width <= 960. { 32. } else { 96. };
        let search_x = Self::EDGE + side + left + control + gap;
        let smart_x = width - Self::EDGE - right - profile - 2. * control - 3. * gap - smart_w;
        let available = (smart_x - search_x - 2. * gap).max(160.);
        let search_w = available.min(560.).round();
        let end = smart_x + smart_w;
        let help = end + gap;
        let settings = help + control + gap;
        let profile_x = settings + control + gap;
        Self {
            width,
            height,
            radius: if full { 0. } else { 20. },
            side,
            top,
            search_x: search_x.round(),
            search_w,
            suggestions_w: search_w,
            smart_x: smart_x.round(),
            smart_w,
            controls: [help.round(), settings.round(), profile_x.round()],
            control,
            profile,
        }
    }

    pub(super) fn inner_radius(self) -> f32 {
        (self.radius - Self::EDGE).max(0.)
    }

    fn lights(self) -> Point<Pixels> {
        let x = if self.side == 68. {
            8.
        } else if self.width <= 900. {
            9.
        } else if self.width <= 1080. {
            13.
        } else {
            18.
        };
        point(px(x), px(Self::EDGE + self.top * 0.5 - 7.))
    }

    fn smart_height(self) -> f32 {
        if self.width <= 960. { 30. } else { 32. }
    }

    fn glass_frames(self) -> [[f32; 4]; 3] {
        let pill = |x: f32, width: f32, height| {
            [
                x.round(),
                Self::EDGE + (self.top - height) * 0.5,
                (x + width).round() - x.round(),
                height,
            ]
        };
        [
            [0., 0., self.width, self.height],
            pill(self.search_x, self.search_w, Self::SEARCH_H),
            pill(self.smart_x, self.smart_w, self.smart_height()),
        ]
    }

    fn row_height(self, dense: bool) -> f32 {
        if dense {
            if self.height <= 720. { 34. } else { 36. }
        } else if self.height <= 720. {
            48.
        } else {
            54.
        }
    }

    fn nav_height(self) -> f32 {
        if self.height <= 760. { 31. } else { 36. }
    }

    pub(super) fn bar(self) -> Div {
        let short = self.height <= 720.;
        let narrow = self.width <= 1080.;
        row()
            .flex_none()
            .h(px(if short { 40. } else { 44. }))
            .pl(px(if narrow { 12. } else { 16. }))
            .pr(px(if narrow { 10. } else { 14. }))
            .gap(px(if narrow { 6. } else { 8. }))
    }

    pub(super) fn title_size(self) -> f32 {
        if self.width <= 900. { 15. } else { 16.5 }
    }

    pub(super) fn split_width(self) -> f32 {
        (self.width * 0.24).clamp(220., 310.).round()
    }

    pub(super) fn reader_width(self, split: bool) -> f32 {
        self.width - self.side - 3. - if split { self.split_width() } else { 0. }
    }

    pub(super) fn composer_inset(self) -> (f32, f32) {
        (14., 12.)
    }
}

impl Mailbox {
    fn top(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let m = self.layout;
        let focused = self.editors["q"].read(cx).focus.is_focused(w);
        let material = self.chrome.is_some() && (!cfg!(feature = "ui-tests") || w.is_visible());
        let dark = self.dark();
        let highlight = if dark {
            rgba(0xdaeaff36)
        } else {
            rgba(0xffffffcc)
        };
        let control_color = if material {
            tint(
                if dark { 0x242a35 } else { 0xfafcff },
                if dark { 0.72 } else { 0.78 },
            )
        } else {
            rgb(p.field).into()
        };
        let [help, settings, profile] = m.controls;
        let menu = Metrics::EDGE
            + m.side
            + if m.width <= 900. {
                7.
            } else if m.width <= 1080. {
                8.
            } else {
                10.
            };
        let search_button = if m.width <= 900. { 24. } else { 26. };
        let search = row()
            .w(px(m.search_w))
            .flex_none()
            .min_w_0()
            .h(px(Metrics::SEARCH_H))
            .pl(px(6.))
            .pr(px(5.))
            .gap(px(4.))
            .rounded_full()
            .occlude()
            .border_1()
            .border_color(highlight)
            .bg(if focused {
                rgb(p.sheet).into()
            } else {
                control_color
            })
            .when(focused, |d| {
                d.shadow(vec![
                    BoxShadow::new(px(0.), px(0.), tint(p.focus, 0.65)).spread_radius(px(2.)),
                ])
            })
            .child(tool("go", "search", Act::Search, p, cx).size(px(search_button)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .text_size(px(13.5))
                    .pl(px(1.))
                    .capture_any_mouse_down(cx.listener(|app, e: &MouseDownEvent, _, cx| {
                        // A second click in an already focused field does not fire on_focus.
                        if e.button == MouseButton::Left {
                            app.hints = true;
                            app.hint_idx = None;
                            cx.notify();
                        }
                    }))
                    .child(self.editors["q"].clone()),
            )
            .when(self.query.is_empty() && m.width > 900., |d| {
                d.child(text("⌘F", 11., p.faint).pr(px(2.)).flex_none())
            })
            .when(!self.query.is_empty(), |d| {
                d.child(tool("clear", "close", Act::Clear, p, cx).size(px(search_button)))
            })
            .child(
                tool("advanced", "tune", Act::Toggle(Popup::Advanced), p, cx)
                    .size(px(search_button)),
            );
        let label = if self.account() == LOCAL {
            "本地邮箱"
        } else {
            self.account()
        };
        let brand = row()
            .w(px(m.side))
            .h_full()
            .flex_none()
            .justify_end()
            .pr(px(if m.width <= 900. {
                9.
            } else if self.narrow {
                10.
            } else {
                14.
            }))
            .when(!self.collapsed, |d| {
                let small = m.width <= 900.;
                d.child(
                    click("brand", Act::Nav("in:inbox".into()), cx)
                        .tooltip(tooltip("返回收件箱"))
                        .occlude()
                        .flex()
                        .items_center()
                        .gap(px(if small { 5. } else { 7. }))
                        .child(
                            row()
                                .size(px(if small { 20. } else { 22. }))
                                .rounded(px(6.))
                                .bg(linear_gradient(
                                    158.,
                                    linear_color_stop(rgb(0x48afff), 0.),
                                    linear_color_stop(rgb(0x0956db), 1.),
                                ))
                                .justify_center()
                                .shadow(vec![
                                    BoxShadow::new(px(0.), px(1.), rgba(0x1967d633).into())
                                        .blur_radius(px(3.)),
                                    BoxShadow::new(px(0.), px(1.), rgba(0xffffffbd).into())
                                        .blur_radius(px(1.))
                                        .inset(),
                                ])
                                .child(icon("logo", if small { 16. } else { 18. }, 0xffffff)),
                        )
                        .child(
                            medium("MailGull", if small { 14. } else { 15. }, p.ink)
                                .line_height(px(if small { 20. } else { 22. }))
                                .whitespace_nowrap(),
                        ),
                )
            });
        row()
            .relative()
            .w_full()
            .h(px(m.top))
            .flex_none()
            .when(material, |d| {
                d.bg(tint(
                    if dark { 0x263245 } else { 0xffffff },
                    if dark { 0.30 } else { 0.28 },
                ))
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move()),
            )
            .child(brand)
            .child(
                tool("menu", "menu", Act::Collapse, p, cx)
                    .occlude()
                    .ml(px(menu - Metrics::EDGE - m.side))
                    .size(px(m.control))
                    .mr(px(m.search_x - menu - m.control)),
            )
            .child(search)
            .child(div().w(px(m.smart_x - m.search_x - m.search_w)).flex_none())
            .child(
                click(
                    "smart",
                    if self.get("q", cx).trim().is_empty() {
                        Act::Toggle(Popup::Smart)
                    } else {
                        Act::Ask(Assist::Interpret)
                    },
                    cx,
                )
                .occlude()
                .tooltip(tooltip("智能搜信"))
                .flex()
                .items_center()
                .justify_center()
                .flex_none()
                .w(px(m.smart_w))
                .h(px(m.smart_height()))
                .gap(px(5.))
                .rounded_full()
                .border_1()
                .border_color(highlight)
                .bg(control_color)
                .hover(move |d| d.bg(tint(p.blue, 0.08)))
                .active(move |d| d.bg(tint(p.blue, 0.14)))
                .child(filled_icon("spark", 15., p.blue))
                .when(m.smart_w > 32., |d| {
                    d.child(medium("智能搜信", 12.5, p.blue))
                }),
            )
            .child(
                tool("help", "help", Act::Toggle(Popup::Help), p, cx)
                    .occlude()
                    .size(px(m.control))
                    .ml(px(help - m.smart_x - m.smart_w)),
            )
            .child(
                tool("settings", "settings", Act::Screen(Screen::Settings), p, cx)
                    .occlude()
                    .size(px(m.control))
                    .ml(px(settings - help - m.control)),
            )
            .child(
                click("profile", Act::Toggle(Popup::Accounts), cx)
                    .occlude()
                    .tooltip(tooltip(format!("切换或添加账号 · {label}")))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_none()
                    .ml(px(profile - settings - m.control))
                    .size(px(m.profile))
                    .rounded_full()
                    .bg(gradient(0x60b7ff, 0x246ad9))
                    .border_1()
                    .border_color(highlight)
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(0.), tint(p.sheet, 0.48)).spread_radius(px(1.5)),
                        BoxShadow::new(px(0.), px(1.), rgba(0x1649a535).into()).blur_radius(px(3.)),
                    ])
                    .when(self.account() == LOCAL, |d| {
                        d.child(icon("local", 15., 0xffffff))
                    })
                    .when(self.account() != LOCAL, |d| {
                        d.child(medium(
                            label
                                .chars()
                                .next()
                                .unwrap_or('M')
                                .to_uppercase()
                                .to_string(),
                            13.,
                            0xffffff,
                        ))
                    }),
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
        let fg = if active { p.on_selected } else { p.ink };
        let symbol = if active {
            filled_icon(glyph, 16., fg)
        } else {
            icon(glyph, 16., if key == "ai" { p.blue } else { p.icons })
        };
        click(format!("nav-{key}"), a, cx)
            .when(self.collapsed, |d| {
                d.tooltip(tooltip(name)).justify_center()
            })
            .flex()
            .flex_none()
            .items_center()
            .when(!self.collapsed, |d| {
                d.px(px(if self.layout.width <= 900. { 10. } else { 12. }))
            })
            .gap(px(if self.narrow { 10. } else { 11. }))
            .rounded_full()
            .when(active, |d| {
                d.bg(rgb(p.selected))
                    .hover(move |d| d.bg(rgb(mix(p.selected, p.on_selected, 0.07))))
            })
            .when(!active, |d| d.hover(move |d| d.bg(tint(p.blue, 0.08))))
            .active(move |d| d.bg(tint(p.blue, 0.14)))
            .child(symbol)
            .when(!self.collapsed, |d| {
                d.child(
                    text(name.to_owned(), 13., fg)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        }),
                )
                .when(count > 0, |d| {
                    d.child(
                        medium(
                            if count > 9999 {
                                "9999+".to_owned()
                            } else {
                                count.to_string()
                            },
                            11.5,
                            if active { fg } else { p.muted },
                        )
                        .font_features(FontFeatures::new([(
                            FontFeatureTag::expect_valid(*b"tnum"),
                            1,
                        )]))
                        .flex_none(),
                    )
                })
            })
    }
    fn sidebar(&self, material: bool, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let dark = self.dark();
        let collapsed = self.collapsed;
        let short = self.layout.height <= 760.;
        let nav = col()
            .w(px(self.layout.side))
            .h_full()
            .flex_none()
            .when(material, |d| {
                d.bg(tint(
                    if dark { 0x1c2634 } else { 0xf4f9ff },
                    if dark { 0.24 } else { 0.33 },
                ))
            })
            .px(px(if collapsed || self.narrow { 9. } else { 12. }))
            .pt(px(3.))
            .gap(px(if self.layout.height <= 720. { 10. } else { 13. }))
            .child(
                click("compose", Act::Compose, cx)
                    .tooltip(tooltip("写邮件 · ⌘N"))
                    .flex()
                    .items_center()
                    .flex_none()
                    .h(px(if short { 34. } else { 36. }))
                    .when(collapsed, |d| d.w(px(36.)).justify_center().self_center())
                    .when(!collapsed, |d| {
                        d.mx(px(3.))
                            .px(px(if self.layout.width <= 900. { 10. } else { 13. }))
                    })
                    .gap(px(7.))
                    .rounded_full()
                    .bg(rgb(p.blue))
                    .shadow(if self.dark() {
                        vec![
                            BoxShadow::new(px(0.), px(2.), rgba(0x01081445).into())
                                .blur_radius(px(4.)),
                        ]
                    } else {
                        vec![
                            BoxShadow::new(px(0.), px(1.5), rgba(0x0f42732b).into())
                                .blur_radius(px(3.)),
                            BoxShadow::new(px(0.), px(1.), rgba(0x0c428328).into())
                                .blur_radius(px(1.5)),
                        ]
                    })
                    .hover(move |d| d.bg(rgb(mix(p.blue, p.on_primary, 0.07))).shadow_md())
                    .active(move |d| d.bg(rgb(mix(p.blue, p.on_primary, 0.14))))
                    .child(icon("write", 16.5, p.on_primary))
                    .when(!collapsed, |d| {
                        d.child(medium("写邮件", 13.5, p.on_primary))
                            .child(spacer())
                            .child(text("⌘N", 11., p.on_primary).font_weight(FontWeight::MEDIUM))
                    }),
            );
        let mut list = col()
            .id("navigation")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(2.));
        let nav_h = px(self.layout.nav_height());
        let nav_height = || nav_h;
        for (name, key, glyph, count) in [
            ("收件箱", "in:inbox", "inbox", self.unread),
            ("已加星标", "is:starred", "star", 0),
            ("稍后提醒", "in:snoozed", "clock", 0),
            ("已发送", "in:sent", "sent", 0),
            ("草稿", "draft", "draft", self.drafts.len()),
            (
                "发件箱",
                "queue",
                "queue",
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
            list = list.child(
                self.sidebar_row((name, key), glyph, selected, count, a, cx)
                    .h(nav_height()),
            );
        }
        list = list.child(
            self.sidebar_row(
                (if self.more { "收起" } else { "更多" }, "more"),
                if self.more { "up" } else { "chev" },
                false,
                0,
                Act::ToggleMore,
                cx,
            )
            .h(nav_height()),
        );
        if self.more {
            list = list.child(
                self.sidebar_row(
                    ("订阅管理", "subscriptions"),
                    "mail",
                    self.screen == Screen::Subscriptions,
                    0,
                    Act::Screen(Screen::Subscriptions),
                    cx,
                )
                .h(nav_height()),
            );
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
                list = list.child(
                    self.sidebar_row(
                        (name, key),
                        glyph,
                        self.screen == Screen::Mail && self.query.is_empty() && self.folder == key,
                        0,
                        Act::Nav(key.into()),
                        cx,
                    )
                    .h(nav_height()),
                );
            }
        }
        if !collapsed {
            list = list.child(
                row()
                    .mt(px(if short { 5. } else { 10. }))
                    .mb(px(2.))
                    .pl(px(12.))
                    .flex_none()
                    .pr(px(3.))
                    .justify_between()
                    .child(medium("标签", 11.5, p.muted))
                    .child(
                        tool("addlabel", "plus", Act::Toggle(Popup::LabelEdit), p, cx)
                            .size(px(24.)),
                    ),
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
                let active =
                    self.screen == Screen::Mail && self.query.is_empty() && self.folder == q;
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
                        .gap(px(if self.narrow { 10. } else { 11. }))
                        .pl(px((if self.layout.width <= 900. { 10. } else { 12. })
                            + if nested {
                                10. * name.matches('/').count().min(3) as f32
                            } else {
                                0.
                            }))
                        .pr(px(4.))
                        .h(px(if short { 30. } else { 32. }))
                        .rounded_full()
                        .flex_none()
                        .when(active, |d| d.bg(rgb(p.selected)))
                        .hover(move |d| d.bg(tint(p.blue, 0.08)))
                        .child(if uid.starts_with("imap-folder:") {
                            icon("folder", 14.5, color)
                        } else {
                            filled_icon("tag", 14.5, color)
                        })
                        .child(
                            text(label, 13., if active { p.on_selected } else { p.ink })
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                }),
                        )
                        .when(!uid.starts_with("imap-folder:"), |d| {
                            d.child(
                                tool(
                                    format!("label-menu-{uid}"),
                                    "more",
                                    Act::EditLabel(uid.clone()),
                                    p,
                                    cx,
                                )
                                .size(px(22.))
                                .invisible()
                                .group_hover("label-row", |s| s.visible()),
                            )
                        }),
                );
            }
            if self.folders.is_empty() {
                list = list.child(text("点 + 创建标签", 11.5, p.faint).pl(px(12.)));
            }
        }
        let status = if self.status.is_empty() {
            match self.account() {
                LOCAL => "本地邮箱",
                _ if self.gmail() => "正在连接 Gmail",
                _ if self.remote_flags() => "正在连接 IMAP",
                _ => "正在连接 POP3",
            }
            .to_owned()
        } else if self.status.starts_with("已同步") && self.remote() {
            format!(
                "{} · {}",
                self.status,
                if self.gmail() {
                    "Gmail"
                } else if self.remote_flags() {
                    "IMAP"
                } else {
                    "POP3"
                }
            )
        } else {
            self.status.clone()
        };
        let dot = if status.starts_with("已同步") {
            p.positive
        } else if status.starts_with("正在") {
            p.blue
        } else {
            p.outline
        };
        nav.child(list)
            .when_some(self.update.available.as_ref(), |d, rel| {
                d.child(
                    click("update-notice", Act::Preference(Preference::Updates), cx)
                        .tooltip(tooltip(format!("新版本 {}", rel.tag)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_none()
                        .gap(px(5.))
                        .py(px(4.))
                        .rounded_full()
                        .bg(rgb(p.chip))
                        .child(icon("download", 14., p.blue))
                        .when(!collapsed, |d| {
                            d.child(medium(format!("新版本 {}", rel.tag), 11.5, p.blue).truncate())
                        }),
                )
            })
            .child(
                click("status", Act::Toggle(Popup::Accounts), cx)
                    .tooltip(tooltip(format!(
                        "{} · {status}",
                        if self.account() == LOCAL {
                            "本地邮箱"
                        } else {
                            self.account()
                        }
                    )))
                    .flex()
                    .items_center()
                    .flex_none()
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(tint(p.ink, 0.10))
                    .h(px(if collapsed {
                        if self.layout.height <= 720. { 30. } else { 36. }
                    } else if self.layout.height <= 720. {
                        38.
                    } else {
                        44.
                    }))
                    .when(collapsed, |d| d.mb(px(3.)).justify_center())
                    .when(!collapsed, |d| d.px(px(11.)))
                    .child(
                        row()
                            .size(px(12.))
                            .rounded_full()
                            .flex_none()
                            .justify_center()
                            .bg(tint(dot, 0.12))
                            .child(div().size(px(7.)).rounded_full().bg(rgb(dot))),
                    )
                    .when(!collapsed, |d| {
                        d.child(
                            text(status, 12., p.muted)
                                .font_weight(FontWeight::MEDIUM)
                                .min_w_0()
                                .flex_1()
                                .truncate(),
                        )
                        .child(icon("switch", 13.5, p.muted))
                    }),
            )
    }
    fn mail_title(&self) -> (&str, &'static str, u32) {
        let p = self.palette();
        if !self.query.is_empty() {
            return ("搜索结果", "search", p.blue);
        }
        if let Some(uid) = self
            .folder
            .strip_prefix("label:\"")
            .and_then(|s| s.strip_suffix('"'))
            && let Some((_, name)) = self.folders.iter().find(|(id, _)| id == uid)
        {
            return (
                name,
                if uid.starts_with("imap-folder:") {
                    "folder"
                } else {
                    "tag"
                },
                self.folder_colors.get(uid).copied().unwrap_or(p.blue),
            );
        }
        let (title, glyph) = match self.folder.as_str() {
            "is:starred" => ("已加星标", "star"),
            "in:snoozed" => ("稍后提醒", "clock"),
            "in:sent" => ("已发送", "sent"),
            "is:important" => ("重要邮件", "important"),
            "in:all" => ("所有邮件", "mailbox"),
            "in:archive" => ("已归档", "archive"),
            "is:muted" => ("已忽略", "mute"),
            "in:spam" => ("垃圾邮件", "spam"),
            "in:trash" => ("回收站", "trash"),
            "in:draft" if self.gmail() => ("Gmail 草稿", "draft"),
            "in:draft" => ("服务器草稿", "draft"),
            _ => ("收件箱", "inbox"),
        };
        (title, glyph, p.blue)
    }
    fn page_check(&self, id: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette();
        let checked = !self.page.rows.is_empty()
            && self
                .page
                .rows
                .iter()
                .all(|r| self.selection.contains(&r.tid));
        let mixed = !checked && !self.selection.is_empty();
        click(id, Act::ToggleAll, cx)
            .tooltip(tooltip("选择或取消选择本页"))
            .role(Role::CheckBox)
            .aria_label("选择本页")
            .aria_toggled(if mixed {
                Toggled::Mixed
            } else if checked {
                Toggled::True
            } else {
                Toggled::False
            })
            .flex()
            .items_center()
            .justify_center()
            .flex_none()
            .size(px(24.))
            .rounded_full()
            .hover(move |d| d.bg(rgb(p.hover)))
            .child(check_box(checked, mixed, p))
    }
    fn select_tools(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        row()
            .flex_none()
            .child(self.page_check("toggle-all", cx).size(px(15.)))
            .child(
                click("select-range", Act::Toggle(Popup::Selection), cx)
                    .aria_label("选择范围")
                    .tooltip(tooltip("选择范围"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .rounded_full()
                    .hover(move |d| d.bg(rgb(p.hover)))
                    .child(icon("chev", 12.5, p.icons)),
            )
    }
    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let reading = self.reading();
        let selected = !self.selection.is_empty();
        let busy = reading || selected;
        let compact = self.layout.width <= 960.;
        let control = if compact { 26. } else { 28. };
        let spacing = if compact { 1. } else { 2. };
        let mut bar = self.layout.bar();
        let mut group = row().flex_none().gap(px(if compact { 1. } else { 2. }));
        if busy {
            if reading {
                group = group.child(tool("back", "back", Act::Back, p, cx).size(px(control)));
            } else {
                group = group
                    .child(self.page_check("selected-all", cx).size(px(15.)))
                    .child(
                        medium(format!("{} 项", self.selection.len()), 13., p.ink)
                            .ml(px(4.))
                            .flex_none(),
                    );
            }
            let restore = matches!(
                self.folder.as_str(),
                "in:trash" | "in:spam" | "in:archive" | "in:snoozed" | "is:muted"
            );
            group = group.child(sep(p).when(compact, |d| d.mx_0()));
            for (id, glyph, action) in [
                (
                    "archive",
                    if restore { "inbox" } else { "archive" },
                    Act::Mark(if restore { "inbox" } else { "archive" }.into()),
                ),
                ("spam", "spam", Act::Mark("spam".into())),
                ("trash", "trash", Act::Mark("trash".into())),
                (
                    "read",
                    if reading { "mail" } else { "read" },
                    Act::Mark(if reading { "unread" } else { "read" }.into()),
                ),
                ("snooze", "clock", Act::Toggle(Popup::Snooze)),
                ("apply-label", "tag", Act::Toggle(Popup::ApplyLabel)),
                ("more", "more", Act::Toggle(Popup::More)),
            ] {
                group = group.child(tool(id, glyph, action, p, cx).size(px(control)));
            }
            bar = bar.child(group).child(spacer());
        } else {
            let (title, glyph, color) = self.mail_title();
            let size = self.layout.title_size();
            bar = bar
                .child(
                    row()
                        .gap(px(7.))
                        .min_w_0()
                        .max_w(relative(0.45))
                        .child(filled_icon(glyph, size * 1.1, color))
                        .child(
                            medium(title.to_owned(), size, p.ink)
                                .line_height(px(22.))
                                .min_w_0()
                                .truncate(),
                        ),
                )
                .when(
                    self.query.is_empty()
                        && self.folder == "in:inbox"
                        && self.unread > 0
                        && self.layout.width > 900.,
                    |d| {
                        d.child(
                            badge(format!("{} 封未读", self.unread), p.on_chip, p.chip)
                                .px(px(7.))
                                .py(px(1.5))
                                .rounded_full()
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                    },
                )
                .child(spacer());
        }
        if self.searching && !self.narrow {
            bar = bar.child(text("检索中…", 11.5, p.muted));
        }
        if !busy {
            bar = bar.child(
                row()
                    .flex_none()
                    .gap(px(spacing))
                    .when(!self.query.is_empty(), |d| {
                        d.child(button(
                            if self.sort == Sort::Recent {
                                "按时间"
                            } else {
                                "最相关"
                            },
                            Act::Sort,
                            p,
                            cx,
                        ))
                    })
                    .child(tool("refresh", "sync", Act::Refresh, p, cx).size(px(control)))
                    .child(tool("more", "more", Act::Toggle(Popup::More), p, cx).size(px(control)))
                    .child(sep(p)),
            );
        }
        let total = self.page.total;
        let start = self.page.offset + 1;
        let end = self.page.offset + self.page.rows.len();
        let current = self
            .page
            .rows
            .iter()
            .position(|r| r.tid == self.reader.tid)
            .map(|i| start + i);
        let page = if total == 0 {
            "0 封".into()
        } else if reading {
            let index = current.map_or("—".into(), |i| i.to_string());
            format!("{index} / {total}")
        } else {
            format!("{start}–{end} / {total}")
        };
        let mut pages = row().flex_none().gap(px(spacing)).child(
            text(page, 12., p.faint)
                .line_height(px(18.))
                .ml(px(2.))
                .mr(px(4.))
                .whitespace_nowrap()
                .flex_none(),
        );
        for (id, glyph, next, enabled) in [
            (
                "prev",
                "left",
                false,
                if reading {
                    current.is_none_or(|i| i > 1)
                } else {
                    start > 1
                },
            ),
            (
                "next",
                "right",
                true,
                if reading {
                    current.is_none_or(|i| i < total)
                } else {
                    end < total
                },
            ),
        ] {
            if enabled {
                pages = pages.child(tool(id, glyph, Act::Page(next), p, cx).size(px(control)));
            } else {
                pages = pages.child(
                    row()
                        .size(px(control))
                        .justify_center()
                        .flex_none()
                        .opacity(0.36)
                        .id(id)
                        .aria_disabled(true)
                        .child(icon(glyph, 15., p.icons)),
                );
            }
        }
        bar.child(
            pages.child(sep(p)).child(
                click("layout", Act::ToggleSplit, cx)
                    .tooltip(tooltip(if self.settings.split {
                        "关闭分栏阅读"
                    } else {
                        "开启分栏阅读"
                    }))
                    .aria_label("分栏阅读")
                    .aria_selected(self.settings.split)
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_none()
                    .size(px(control))
                    .rounded_full()
                    .hover(move |d| d.bg(rgb(p.hover)))
                    .when(self.settings.split, |d| {
                        d.bg(rgb(p.selected))
                            .child(filled_icon("panel", 16., p.on_selected))
                    })
                    .when(!self.settings.split, |d| {
                        d.child(icon("panel", 16., p.icons))
                    }),
            ),
        )
    }
    fn tabs(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let mut tabs = row()
            .h(px(if self.layout.height <= 760. { 36. } else { 38. }))
            .px(px(if self.narrow { 12. } else { 16. }))
            .gap(px(if self.layout.width <= 900. { 2. } else { 4. }))
            .flex_none()
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                self.select_tools(cx)
                    .mr(px(if self.narrow { 2. } else { 6. })),
            );
        for (i, (name, glyph)) in [
            ("主要", "inbox"),
            ("社交", "social"),
            ("推广", "promo"),
            ("更新", "updates"),
            ("论坛", "forums"),
        ]
        .into_iter()
        .enumerate()
        {
            let active = i == self.category;
            let c = if active { p.blue } else { p.icons };
            let count = self.counts[i];
            let max_w = if self.narrow { 112. } else { 136. };
            tabs = tabs.child(
                click(("category", i), Act::Tab(i), cx)
                    .role(Role::Tab)
                    .aria_selected(active)
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(max_w))
                    .rounded_t(px(8.))
                    .hover(move |d| d.bg(tint(p.blue, 0.08)))
                    .active(move |d| d.bg(tint(p.blue, 0.14)))
                    .child(if active {
                        filled_icon(glyph, 15.5, c)
                    } else {
                        icon(glyph, 15.5, c)
                    })
                    .child(text(name, 13., c).font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    }))
                    .when(self.layout.width > 900. && count > 0 && i != 0, |d| {
                        d.child(
                            text(
                                if count > 999 {
                                    "999+".to_owned()
                                } else {
                                    count.to_string()
                                },
                                10.5,
                                if active { p.on_selected } else { p.icons },
                            )
                            .px(px(5.))
                            .min_w(px(17.))
                            .line_height(px(16.))
                            .text_center()
                            .rounded_full()
                            .font_weight(FontWeight::SEMIBOLD)
                            .bg(if active {
                                tint(p.selected, 1.)
                            } else {
                                tint(p.icons, 0.08)
                            }),
                        )
                    })
                    .when(active, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .w(px(52.))
                                .max_w(relative(0.68))
                                .h(px(2.5))
                                .rounded_t(px(2.5))
                                .bg(rgb(c)),
                        )
                    }),
            );
        }
        tabs
    }
    fn chips(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette();
        let mut bar = row()
            .id("query-conditions")
            .max_h(px(96.))
            .overflow_y_scroll()
            .py(px(5.))
            .px(px(if self.narrow { 12. } else { 16. }))
            .gap(px(6.))
            .flex_wrap()
            .flex_none()
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                self.select_tools(cx)
                    .mr(px(if self.narrow { 2. } else { 6. })),
            );
        if self.query.is_empty() {
            return bar.child(text(format!("{} 个会话", self.page.total), 12., p.faint));
        }
        for (index, clause) in query::forms::display_clauses(&self.query)
            .into_iter()
            .enumerate()
        {
            let label = format!("移除 {clause}");
            bar = bar.child(
                click(("condition", index), Act::RemoveChip(index), cx)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(5.))
                    .h(px(26.))
                    .max_w(px(210.))
                    .px(px(9.))
                    .rounded(px(6.))
                    .aria_label(label.clone())
                    .tooltip(tooltip(label))
                    .bg(rgb(p.chip))
                    .hover(move |d| d.bg(rgb(p.selected)))
                    .child(
                        text(clause.to_owned(), 12., p.on_chip)
                            .line_height(px(17.))
                            .font_weight(FontWeight::MEDIUM)
                            .min_w_0()
                            .truncate(),
                    )
                    .child(icon("close", 12., p.on_chip)),
            );
        }
        bar.child(button("筛选", Act::Toggle(Popup::Advanced), p, cx))
    }
    fn mail_row(&self, i: usize, height: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let r = &self.page.rows[i];
        let p = self.palette();
        let checked = self.selection.contains(&r.tid);
        let focused = self.keyboard_cursor && i == self.cursor && !self.reading();
        let chosen = checked || self.reader.tid == r.tid || focused;
        let unread = r.has(UNREAD);
        let starred = r.has(STAR);
        let dense = self.settings.compact;
        let split = self.reading() && self.settings.split;
        let short = self.layout.width <= 900.;
        let gap = if short { 6. } else { 8. };
        let padding = if self.narrow { 12. } else { 16. };
        let name = compact(display_name(&r.sender), 120);
        let sender = if name.is_empty() {
            "未知发件人"
        } else {
            name.as_str()
        };
        let clean_subject = compact(&r.subject, 240);
        let subject = if clean_subject.is_empty() {
            "（无主题）"
        } else {
            clean_subject.as_str()
        };
        let make_text = |value: &str, size: f32| {
            div()
                .text_size(px(size))
                .line_height(px(18.))
                .text_color(tint(p.ink, if unread { 0.96 } else { 1. }))
                .min_w_0()
                .truncate()
                .font_weight(if unread {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .child(highlight(value, &self.page.highlights, p))
        };
        let preview = div()
            .min_w_0()
            .text_size(px(12.))
            .font_weight(FontWeight::NORMAL)
            .text_color(tint(
                p.faint,
                if split || self.dark() { 0.94 } else { 0.86 },
            ))
            .line_height(px(SPLIT_PREVIEW))
            .truncate()
            .child(highlight(
                &compact(&markup::clean_plain(&r.snippet, ""), 148),
                &self.page.highlights,
                p,
            ));
        let star = click(
            ("star", r.id as u64),
            Act::Star(r.star_id, if starred { r.star } else { 0 }),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .size(px(24.))
        .rounded_full()
        .tooltip(tooltip(if starred {
            "取消星标 · 右键更换样式"
        } else {
            "加星标 · 右键选择样式"
        }))
        .aria_label("星标")
        .aria_selected(starred)
        .hover(move |d| d.bg(tint(p.warm, 0.12)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener({
                let id = r.star_id;
                move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.perform(Act::ShowStars(id), w, cx)
                }
            }),
        )
        .child(if starred {
            star_symbol(r.star, STAR_COLORS[(r.star as usize).min(11)])
        } else {
            icon("star", 15.5, p.outline).into_any_element()
        });
        let hover = if chosen { p.selected } else { p.hover };
        let mut line = click(("thread", r.tid as u64), Act::Open(r.tid), cx)
            .group("mail-row")
            .relative()
            .flex()
            .items_center()
            .w_full()
            .h(px(height))
            .flex_none()
            .overflow_hidden()
            .when(chosen, |d| d.bg(rgb(p.chosen)))
            .when(unread && !chosen && !split, |d| {
                d.bg(tint(
                    if self.dark() { 0xffffff } else { p.sheet },
                    if self.dark() { 0.05 } else { 0.28 },
                ))
            })
            .border_b_1()
            .border_color(if self.dark() {
                rgba(0xc1daff23)
            } else {
                rgba(0x26365518)
            })
            .aria_selected(chosen)
            .when(focused, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(3.))
                        .bg(rgb(p.focus)),
                )
            })
            .hover(move |d| d.bg(rgb(hover)));
        if split {
            return line
                .px(px(12.))
                .py(px(8.))
                .flex_col()
                .items_stretch()
                .gap(px(2.))
                .child(
                    row()
                        .gap(px(6.))
                        .justify_between()
                        .h(px(SPLIT_LINE))
                        .overflow_hidden()
                        .flex_none()
                        .child(
                            medium(sender.to_owned(), 13., p.ink)
                                .line_height(px(SPLIT_LINE))
                                .min_w_0()
                                .truncate(),
                        )
                        .child(
                            text(time_label(r.ts, false), 11.5, p.faint)
                                .line_height(px(SPLIT_LINE))
                                .group_hover("mail-row", |d| d.invisible())
                                .flex_none(),
                        ),
                )
                .child(
                    row()
                        .gap(px(6.))
                        .h(px(SPLIT_LINE))
                        .overflow_hidden()
                        .flex_none()
                        .when(unread, |d| {
                            d.child(
                                div()
                                    .size(px(6.))
                                    .rounded_full()
                                    .flex_none()
                                    .bg(rgb(0x0071e3)),
                            )
                        })
                        .child(
                            text(subject.to_owned(), 13., p.ink)
                                .line_height(px(SPLIT_LINE))
                                .min_w_0()
                                .truncate(),
                        ),
                )
                .child(preview.h(px(SPLIT_PREVIEW)).flex_none())
                .child(
                    star.absolute()
                        .right(px(8.))
                        .top(px(5.))
                        .invisible()
                        .group_hover("mail-row", |d| d.visible()),
                );
        }
        let avatar_size = if short || dense { 24. } else { 28. };
        line = line
            .px(px(padding))
            .gap(px(gap))
            .child(
                click(("check", r.id as u64), Act::Select(r.tid), cx)
                    .role(Role::CheckBox)
                    .aria_label(format!("选择 {subject}"))
                    .aria_toggled(if checked {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(15.))
                    .flex_none()
                    .rounded(px(3.5))
                    .hover(move |d| d.bg(tint(p.blue, 0.10)))
                    .child(check_box(checked, false, p)),
            )
            .child(star.w(px(20.)))
            .child(self.sender_avatar(sender, avatar_size))
            .child(
                row()
                    .w(px(if short {
                        76.
                    } else if self.narrow {
                        94.
                    } else {
                        112.
                    }))
                    .flex_none()
                    .gap(px(4.))
                    .child(make_text(sender, 13.))
                    .when(r.count > 1, |d| {
                        d.child(text(r.count.to_string(), 11., p.faint).flex_none())
                    }),
            );
        let mut heading = row()
            .min_w_0()
            .gap(px(6.))
            .overflow_hidden()
            .child(make_text(subject, if short { 13. } else { 13.5 }));
        if r.has(DRAFT) {
            heading = heading.child(label_tag("草稿", p.bad, p));
        }
        for (id, label) in self
            .folders
            .iter()
            .filter(|(id, _)| r.labels.contains(id))
            .take(if self.narrow || dense { 1 } else { 2 })
        {
            let name = label.rsplit('/').next().unwrap_or(label).trim();
            let tone = self.folder_colors.get(id).copied().unwrap_or(p.blue);
            heading =
                heading.child(label_tag(name, tone, p).max_w(px(if short { 56. } else { 88. })));
        }
        let summary = if dense {
            row()
                .gap(px(8.))
                .child(heading.max_w(relative(0.68)).flex_shrink_0())
                .child(preview.flex_1())
        } else {
            col().gap(px(1.5)).child(heading).child(preview)
        };
        let mut actions = row()
            .absolute()
            .right(px(padding))
            .top_0()
            .bottom_0()
            .gap(px(if short { 0. } else { 2. }))
            .pl(px(4.))
            .bg(rgb(hover))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(-14.))
                    .w(px(14.))
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(tint(hover, 0.), 0.),
                        linear_color_stop(rgb(hover), 1.),
                    )),
            )
            .invisible()
            .group_hover("mail-row", |d| d.visible());
        for (id, glyph, label, key) in [
            ("row-archive", "archive", "归档", "archive"),
            if unread {
                ("row-read", "read", "标为已读", "read")
            } else {
                ("row-read", "mail", "标为未读", "unread")
            },
            ("row-snooze", "clock", "稍后提醒", "snooze"),
            ("row-trash", "trash", "移到回收站", "trash"),
        ] {
            let action = if key == "snooze" {
                Act::Toggle(Popup::RowSnooze(r.tid))
            } else {
                Act::RowAction(r.tid, Box::new(Act::Mark(key.into())))
            };
            let color = if key == "trash" { p.bad } else { p.blue };
            actions = actions.child(
                click((id, r.id as u64), action, cx)
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(if self.narrow { 24. } else { 26. }))
                    .rounded_full()
                    .tooltip(tooltip(label))
                    .aria_label(label)
                    .hover(move |d| d.bg(tint(color, 0.12)))
                    .child(icon(glyph, 15., p.icons)),
            );
        }
        let when = row()
            .flex_none()
            .justify_end()
            .gap(px(6.))
            .font_features(FontFeatures::new([(
                FontFeatureTag::expect_valid(*b"tnum"),
                1,
            )]))
            .when(unread, |d| {
                d.child(div().size(px(6.)).rounded_full().bg(rgb(p.blue)))
            })
            .child(
                text(
                    time_label(r.ts, false),
                    11.5,
                    if unread { p.blue } else { p.faint },
                )
                .line_height(px(16.))
                .when(unread, |d| d.min_w(px(34.)).text_right())
                .whitespace_nowrap()
                .when(unread, |d| d.font_weight(FontWeight::MEDIUM)),
            );
        line.child(summary.flex_1().min_w_0().overflow_hidden())
            .child(
                row()
                    .flex_none()
                    .gap(px(6.))
                    .group_hover("mail-row", |d| d.invisible())
                    .when(r.has(IMPORTANT), |d| {
                        d.child(icon("important", 13.5, 0xf29e0a))
                    })
                    .when(!r.files.is_empty() && !short, |d| {
                        d.child(icon("paperclip", 14.5, p.faint))
                    })
                    .child(when.min_w(px(if short {
                        46.
                    } else if self.narrow {
                        52.
                    } else {
                        58.
                    }))),
            )
            .child(actions)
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
            if self.searching {
                return col().flex_1().items_center().justify_center().child(medium(
                    "正在打开邮箱…",
                    14.,
                    p.ink,
                ));
            }
            let (title, detail, action) = if self.query.is_empty() {
                (
                    "暂无邮件",
                    "这里暂时没有会话。",
                    button("返回收件箱", Act::Nav("in:inbox".into()), p, cx),
                )
            } else {
                (
                    "没有匹配的邮件",
                    "试试其他关键词，或移除筛选条件。",
                    button("清空搜索", Act::Clear, p, cx),
                )
            };
            return col().flex_1().min_h_0().child(
                self.empty_records("mail", title, detail).pb(px(24.)).child(
                    action
                        .px(px(14.))
                        .bg(rgb(p.chip))
                        .text_color(rgb(p.on_chip)),
                ),
            );
        }
        let view = cx.entity();
        let height = if self.reading() && self.settings.split {
            SPLIT_ROW
        } else {
            self.layout.row_height(self.settings.compact)
        };
        let scrolls = self.page.rows.len() as f32 * height
            > self.layout.height
                - self.layout.top
                - 3.
                - if self.layout.height <= 720. { 40. } else { 44. }
                - if self.reading() {
                    0.
                } else if self.layout.height <= 760. {
                    36.
                } else {
                    38.
                };
        let viewport = div()
            .flex_1()
            .min_h_0()
            .size_full()
            .overflow_hidden()
            .when(scrolls, |d| d.pr(px(8.)));
        let list = uniform_list("mail-rows", self.page.rows.len(), move |range, _, cx| {
            view.update(cx, |this, cx| {
                range
                    .filter(|&i| i < this.page.rows.len())
                    .map(|i| this.mail_row(i, height, cx))
                    .collect::<Vec<_>>()
            })
        })
        .track_scroll(&self.scroll)
        .size_full();
        viewport.child(list)
    }
    fn welcome(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        col()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .child(icon(
                "inbox",
                32.,
                if self.dark() { p.blue } else { 0x0066cc },
            ))
            .child(medium("欢迎使用 MailGull", 16., p.ink).line_height(px(22.)))
            .child(
                text(
                    "添加邮箱，或拖入 EML、MBOX 文件，在本机阅读和搜索邮件。",
                    13.,
                    p.muted,
                )
                .line_height(px(20.)),
            )
            .child(
                row()
                    .mt(px(4.))
                    .gap(px(8.))
                    .child(primary(
                        "添加邮箱",
                        Act::Server(account::Action::New),
                        p,
                        cx,
                    ))
                    .when(oauth::google_client_id().is_some(), |d| {
                        d.child(button("使用 Google 登录", Act::Login, p, cx).bg(rgb(p.chip)))
                    })
                    .child(
                        button("导入邮件", Act::Import, p, cx)
                            .px(px(14.))
                            .bg(rgb(p.chip))
                            .text_color(rgb(p.on_chip)),
                    ),
            )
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
                                .w(px(self.layout.split_width()))
                                .h_full()
                                .border_r_1()
                                .border_color(rgb(p.border))
                                .flex_none()
                                .child(self.list(cx)),
                        )
                        .child(self.reader_view(cx)),
                );
            } else {
                panel = panel.child(divider(p)).child(self.reader_view(cx));
            }
        } else {
            if self.query.is_empty() && self.folder == "in:inbox" {
                let welcome = self.account() == LOCAL
                    && self.category == 0
                    && self.page.rows.is_empty()
                    && !self.searching;
                if !welcome {
                    panel = panel.child(self.tabs(cx));
                }
            } else {
                panel = panel.child(self.chips(cx));
                if !self.query.is_empty() && self.ai.action.is_some() && self.draft.is_none() {
                    panel = panel.child(self.answer(cx));
                }
            }
            panel = panel.child(self.list(cx));
        }
        panel
    }
}

impl Render for Mailbox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = Metrics::for_window(window, self.collapsed);
        if self.layout.lights() != metrics.lights() && self.chrome.is_some() {
            window.set_traffic_light_position(metrics.lights());
        }
        self.layout = metrics;
        self.narrow = metrics.width <= 1080.;
        let dark = self.dark();
        let material =
            self.chrome.is_some() && (!cfg!(feature = "ui-tests") || window.is_visible());
        if let Some((_, host)) = &self.chrome {
            host.update(metrics.glass_frames(), metrics.radius, dark, 1);
        }
        if let Some(f) = self.focus_after.take() {
            if let Some(editor) = self.editors.get(&f) {
                editor.read(cx).focus.clone().focus(window, cx);
            } else {
                self.root.focus(window, cx);
            }
        }
        self.after_paint(window, cx);
        self.sync_web(window, cx);
        let p = self.palette();
        let content = match self.screen {
            Screen::Mail => self.mail_panel(cx).into_any_element(),
            Screen::Settings => self.preferences(cx).into_any_element(),
            Screen::Subscriptions => self.subscription_view(cx).into_any_element(),
            Screen::Drafts | Screen::Queue => self.saved(cx).into_any_element(),
            Screen::InboxAI => self.inbox_ai(cx).into_any_element(),
        };
        let radius = metrics.radius;
        let mut ui = col()
            .id("mailgull")
            .relative()
            .occlude()
            .when(
                self.chrome.is_none() || (cfg!(feature = "ui-tests") && !window.is_visible()),
                |d| d.bg(rgb(p.base)),
            )
            .rounded(px(radius))
            .overflow_hidden()
            .border_1()
            .border_color(if dark {
                rgba(0xffffff22)
            } else {
                rgba(0xffffffcc)
            })
            .track_focus(&self.root)
            .size_full()
            .text_color(rgb(p.ink))
            .text_size(px(13.))
            .font_family(".AppleSystemUIFont")
            .line_height(relative(1.45))
            .on_action(
                cx.listener(|this, _: &crate::NewMail, w, cx| this.perform(Act::Compose, w, cx)),
            )
            .on_action(cx.listener(|this, _: &crate::CheckUpdate, w, cx| {
                this.screen = Screen::Settings;
                this.preference = Preference::Updates;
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
            .child(self.top(window, cx))
            .child(
                row()
                    .items_start()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(material, cx))
                    .child(
                        col()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .bg(tint(
                                if dark { 0x1c2027 } else { 0xffffff },
                                if material { 0.44 } else { 0.94 },
                            ))
                            .rounded_tl(px(14.))
                            .rounded_br(px(metrics.inner_radius()))
                            .border_t_1()
                            .border_l_1()
                            .border_color(if dark {
                                rgba(0xffffff1c)
                            } else {
                                rgba(0xffffffcc)
                            })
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
            let notice = row()
                .max_w(px(560.))
                .min_h(px(36.))
                .pl(px(14.))
                .pr(px(6.))
                .py(px(4.))
                .gap(px(8.))
                .occlude()
                .bg(rgb(p.sheet))
                .border_1()
                .border_color(rgb(if b.bad { p.bad } else { p.border }))
                .shadow_lg()
                .rounded(px(10.))
                .child(text(b.message.clone(), 12.5, if b.bad { p.bad } else { p.ink }).min_w_0())
                .when_some(b.undo, |d, id| {
                    d.child(button("撤销", Act::UndoSend(id), p, cx))
                })
                .child(
                    div()
                        .id("dismiss")
                        .cursor_pointer()
                        .aria_label("关闭提示")
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_none()
                        .size(px(26.))
                        .rounded_full()
                        .hover(move |d| d.bg(rgb(p.hover)))
                        .child(icon("close", 14., p.icons))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.banner = None;
                            cx.notify();
                        })),
                );
            ui = ui.child(
                row()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(16.))
                    .justify_center()
                    .child(notice),
            );
        }
        // Inset highlights follow the glass window, including its rounded corners.
        ui = ui.child(
            div()
                .absolute()
                .inset_0()
                .rounded(px((radius - 2.).max(0.)))
                .border_l_1()
                .border_t_1()
                .when(!dark, |d| {
                    d.shadow(vec![
                        BoxShadow::new(px(0.), px(1.), rgba(0xffffffd9).into())
                            .blur_radius(px(1.))
                            .inset(),
                        BoxShadow::new(px(-1.), px(0.), rgba(0xffffffcc).into())
                            .blur_radius(px(2.))
                            .inset(),
                    ])
                })
                .border_color(if dark {
                    rgba(0xdaeaff28)
                } else {
                    rgba(0xffffffad)
                }),
        );
        // Put the native background behind the root drop target as well as its controls.
        div()
            .relative()
            .size_full()
            .when_some(self.chrome.as_ref(), |d, (view, _)| {
                d.child(div().absolute().inset_0().child(view.clone()))
            })
            .child(ui)
    }
}

#[cfg(test)]
mod tests {
    use super::Metrics;
    use gpui::{px, size};

    #[test]
    fn native_glass_tracks_the_edges_of_the_visible_controls() {
        for (width, height, collapsed, sidebar, search, smart) in [
            (
                880.,
                560.,
                true,
                69.,
                [106., 11., 560., 34.],
                [745., 13., 32., 30.],
            ),
            (
                880.,
                560.,
                false,
                171.,
                [208., 11., 529., 34.],
                [745., 13., 32., 30.],
            ),
            (
                1080.,
                720.,
                false,
                189.,
                [232., 11., 560., 34.],
                [865., 12., 96., 32.],
            ),
            (
                1280.,
                820.,
                false,
                212.,
                [261., 15., 560., 34.],
                [1048., 16., 96., 32.],
            ),
            (
                1440.,
                900.,
                false,
                231.,
                [280., 15., 560., 34.],
                [1208., 16., 96., 32.],
            ),
            (
                1920.,
                1080.,
                false,
                231.,
                [280., 15., 560., 34.],
                [1688., 16., 96., 32.],
            ),
        ] {
            let metrics = Metrics::new(size(px(width), px(height)), collapsed, true);
            assert_eq!(metrics.side + Metrics::EDGE, sidebar);
            assert_eq!(metrics.radius, 0.);
            assert_eq!(metrics.inner_radius(), 0.);
            assert_eq!(
                metrics.glass_frames(),
                [[0., 0., width, height], search, smart]
            );
        }
    }

    #[test]
    fn floating_window_uses_compact_desktop_metrics() {
        let m = Metrics::new(size(px(1367.), px(913.)), false, false);
        assert_eq!((m.side, m.nav_height(), m.radius), (226., 36., 20.));
        assert_eq!(m.inner_radius(), 19.);
        assert_eq!(
            m.glass_frames(),
            [
                [0., 0., 1367., 913.],
                [276., 15., 560., 34.],
                [1135., 16., 96., 32.],
            ]
        );
        assert_eq!(m.row_height(false), 54.);
        assert_eq!(m.row_height(true), 36.);
    }
}
