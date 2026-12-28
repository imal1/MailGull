use super::*;
use mail::{Auth, Config, Credential, Provider, Receive, Tls};

const FIELDS: &[(&str, &str)] = &[
    ("mx_email", "name@example.com"),
    ("mx_password", "请输入授权码或专用密码"),
    ("mx_smtp_password", "发信专用密码或授权码"),
    ("mx_in_host", "收信服务器域名"),
    ("mx_out_host", "发信服务器域名"),
    ("mx_in_port", "端口"),
    ("mx_out_port", "端口"),
    ("mx_in_user", "收信登录名"),
    ("mx_out_user", "发信登录名"),
];

#[derive(Clone)]
pub(super) enum Action {
    New,
    Edit,
    Choose,
    Provider(Option<Provider>),
    Protocol(Receive),
    Advanced,
    Tls(bool, Tls),
    GooglePassword,
    AppPasswordHelp,
    Separate,
    Append,
    Confirm,
    Submit,
    #[cfg(feature = "ui-tests")]
    Probe,
    #[cfg(feature = "ui-tests")]
    TestSaved,
}
#[derive(Default)]
pub(super) struct Form {
    pub(super) editing: bool,
    pub(super) scroll: ScrollHandle,
    cfg: Config,
    address: String,
    manual: bool,
    choosing: bool,
    advanced: bool,
    confirmed: bool,
    pub(super) pending: Option<(String, bool)>,
    pub(super) result: Option<(bool, String)>,
}
fn action(a: Action) -> Act {
    Act::Server(a)
}
fn allowed(_cfg: &Config, _address: &str) -> Result<()> {
    #[cfg(feature = "ui-tests")]
    if std::env::args_os().any(|arg| arg == "--ui-test") {
        ensure!(
            matches!(_address, "imap@example.test" | "pop@example.test")
                && _cfg.auth == Auth::Password
                && [&_cfg.incoming, &_cfg.outgoing]
                    .iter()
                    .all(|ep| ep.host == "127.0.0.1" && ep.port >= 1024),
            "原生测试仅允许回环地址和合成账号"
        );
    }
    Ok(())
}
impl Mailbox {
    fn forget_passwords(&self, cx: &mut Context<Self>) {
        self.set("mx_password", "", cx);
        self.set("mx_smtp_password", "", cx);
    }
    pub(super) fn close_server(&mut self, cx: &mut Context<Self>) {
        self.forget_passwords(cx);
        self.editors.retain(|k, _| !k.starts_with("mx_"));
        // An explicit save can continue in the background. A dismissed probe
        // may finish later, but must never change a newly opened form.
        let pending = self.server.pending.take().filter(|p| p.1);
        self.server = Form {
            pending,
            ..Form::default()
        };
    }
    fn apply_preset(&mut self, mut cfg: Config, cx: &mut Context<Self>) {
        if cfg.client_id.is_empty() {
            let registered = match cfg.auth {
                Auth::Google => oauth::google_client_id(),
                Auth::Microsoft => mail::microsoft_client_id(),
                Auth::Password => None,
            };
            cfg.client_id = registered.unwrap_or_default().to_owned();
        }
        self.forget_passwords(cx);
        self.server.confirmed = false;
        for (k, v) in [
            ("mx_in_host", &cfg.incoming.host),
            ("mx_in_user", &cfg.incoming.login),
            ("mx_out_host", &cfg.outgoing.host),
            ("mx_out_user", &cfg.outgoing.login),
        ] {
            self.set(k, v, cx)
        }
        self.set("mx_in_port", cfg.incoming.port.to_string(), cx);
        self.set("mx_out_port", cfg.outgoing.port.to_string(), cx);
        self.server.cfg = cfg;
    }
    fn start_server(&mut self, editing: bool, cx: &mut Context<Self>) -> Result<()> {
        ensure!(self.server.pending.is_none(), "正在验证邮箱，请稍后再试");
        ensure!(self.uploading.is_none(), "正在同步草稿，请稍候");
        let (address, cfg) = if editing {
            (
                self.account().to_owned(),
                self.settings.mail.clone().context("此账号未使用邮件协议")?,
            )
        } else {
            (String::new(), Provider::Custom.config("", Receive::Imap))
        };
        for &(name, hint) in FIELDS {
            if !self.editors.contains_key(name) {
                self.add_editor(name, hint, cx);
            }
        }
        self.set("mx_email", &address, cx);
        self.server = Form {
            editing,
            address,
            manual: editing,
            advanced: editing,
            ..Form::default()
        };
        self.apply_preset(cfg, cx);
        self.popup = Some(Popup::Server);
        self.hints = false;
        if self.banner.as_ref().is_some_and(|b| b.undo.is_none()) {
            self.banner = None;
        }
        self.focus(if !editing {
            "mx_email"
        } else if self.server.cfg.auth == Auth::Password {
            "mx_password"
        } else {
            "root"
        });
        Ok(())
    }
    pub(super) fn account_edited(&mut self, k: &str, cx: &mut Context<Self>) {
        if self.popup != Some(Popup::Server) || self.server.pending.is_some() {
            return;
        }
        self.server.result = None;
        match k {
            "mx_password" | "mx_smtp_password" => (),
            "mx_email" if !self.server.editing => {
                let address = self.get("mx_email", cx).trim().to_lowercase();
                let old = &self.server.cfg;
                let provider = if self.server.manual {
                    old.provider
                } else {
                    Provider::detect(&address)
                };
                let mut next = provider.config(&address, old.receive);
                if provider == old.provider {
                    let base = provider.config(&self.server.address, old.receive);
                    let mut current = self.read_server(cx);
                    for (new, before, entered) in [
                        (&mut next.incoming, base.incoming, &mut current.incoming),
                        (&mut next.outgoing, base.outgoing, &mut current.outgoing),
                    ] {
                        if before.login != entered.login {
                            new.login = std::mem::take(&mut entered.login);
                        }
                        if before.host != entered.host {
                            new.host = std::mem::take(&mut entered.host);
                        }
                        new.tls = entered.tls;
                        new.port = entered.port;
                    }
                    next.auth = old.auth;
                    next.separate_password = old.separate_password;
                    next.append_sent = old.append_sent;
                    next.tenant = current.tenant;
                    next.client_id = current.client_id;
                }
                self.server.address = address;
                self.apply_preset(next, cx);
            }
            _ => {
                self.server.confirmed = false;
                self.forget_passwords(cx);
            }
        }
    }
    pub(super) fn read_server(&self, cx: &App) -> Config {
        let mut cfg = self.server.cfg.clone();
        for (out, ep) in [(false, &mut cfg.incoming), (true, &mut cfg.outgoing)] {
            let prefix = if out { "mx_out" } else { "mx_in" };
            ep.host = self.get(&format!("{prefix}_host"), cx).trim().into();
            ep.login = self.get(&format!("{prefix}_user"), cx).trim().into();
            ep.port = self
                .get(&format!("{prefix}_port"), cx)
                .trim()
                .parse()
                .unwrap_or(0);
        }
        cfg
    }
    fn needs_check(&self, cfg: &Config) -> bool {
        let preset = cfg.provider.config(&self.server.address, cfg.receive);
        cfg.provider == Provider::Custom
            || cfg.incoming != preset.incoming
            || cfg.outgoing != preset.outgoing
    }
    pub(super) fn server_tab(&mut self, back: bool, w: &Window, cx: &App) {
        let f = &self.server;
        if f.pending.is_some() {
            return;
        }
        let mut names = Vec::new();
        if !f.editing {
            names.push("mx_email");
        }
        if f.advanced && (f.cfg.auth == Auth::Password || !f.cfg.client_id.is_empty()) {
            names.extend([
                "mx_in_host",
                "mx_in_port",
                "mx_in_user",
                "mx_out_host",
                "mx_out_port",
                "mx_out_user",
            ]);
        }
        if f.cfg.auth == Auth::Password {
            names.push("mx_password");
            if f.cfg.separate_password {
                names.push("mx_smtp_password");
            }
        }
        if names.is_empty() {
            return;
        }
        let selected = names
            .iter()
            .position(|k| self.editors[*k].read(cx).focus.is_focused(w));
        let n = names.len();
        let target = if back {
            (selected.unwrap_or(0) + n - 1) % n
        } else {
            selected.map_or(0, |i| (i + 1) % n)
        };
        match names[target] {
            "mx_password" | "mx_smtp_password" => f.scroll.scroll_to_bottom(),
            _ => f.scroll.set_offset(Point::default()),
        }
        self.focus(names[target]);
    }
    pub(super) fn server_action(&mut self, a: Action, cx: &mut Context<Self>) -> Result<()> {
        match a {
            Action::New => return self.start_server(false, cx),
            Action::Edit => return self.start_server(true, cx),
            #[cfg(feature = "ui-tests")]
            Action::TestSaved => {
                allowed(
                    self.settings.mail.as_ref().context("账号未配置")?,
                    self.account(),
                )?;
                self.toast("正在验证收信和发信登录…", false, None, cx);
                self.launch(move |db| {
                    mail::test_saved(&db.settings()?)?;
                    Ok(Event::Preferences(
                        "收信、SMTP 加密登录均通过，未发送邮件".into(),
                    ))
                });
                return Ok(());
            }
            _ if self.popup != Some(Popup::Server) || self.server.pending.is_some() => {
                return Ok(());
            }
            _ => (),
        }
        self.server.result = None;
        match a {
            Action::Choose => self.server.choosing = !self.server.choosing,
            Action::Provider(selected) => {
                self.server.manual = selected.is_some();
                let provider = selected.unwrap_or_else(|| Provider::detect(&self.server.address));
                self.server.choosing = false;
                self.server.advanced = provider == Provider::Custom;
                self.apply_preset(
                    provider.config(&self.server.address, self.server.cfg.receive),
                    cx,
                );
                self.focus(if self.server.address.is_empty() && !self.server.editing {
                    "mx_email"
                } else {
                    "root"
                });
            }
            Action::Protocol(receive) => {
                let mut cfg = self.read_server(cx);
                if cfg.receive == receive || cfg.provider == Provider::Icloud {
                    return Ok(());
                }
                let old = cfg.provider.config(&self.server.address, cfg.receive);
                let next = cfg.provider.config(&self.server.address, receive);
                if cfg.incoming.host == old.incoming.host {
                    cfg.incoming.host = next.incoming.host;
                }
                cfg.incoming.port = cfg.incoming.tls.port(Some(receive));
                cfg.receive = receive;
                cfg.append_sent = next.append_sent;
                self.apply_preset(cfg, cx);
            }
            Action::Advanced => {
                self.server.advanced = !self.server.advanced;
                self.focus("root");
            }
            Action::Tls(out, tls) => {
                let mut cfg = self.read_server(cx);
                let ep = if out {
                    &mut cfg.outgoing
                } else {
                    &mut cfg.incoming
                };
                if ep.tls != tls {
                    ep.tls = tls;
                    ep.port = tls.port((!out).then_some(cfg.receive));
                    self.apply_preset(cfg, cx);
                }
            }
            Action::AppPasswordHelp => {
                native::open_https("https://myaccount.google.com/apppasswords")?
            }
            Action::GooglePassword => {
                ensure!(
                    self.server.cfg.provider == Provider::Google,
                    "请先选择 Gmail"
                );
                self.forget_passwords(cx);
                let cfg = &mut self.server.cfg;
                cfg.separate_password = false;
                cfg.auth = if cfg.auth == Auth::Google {
                    Auth::Password
                } else {
                    if cfg.client_id.is_empty() {
                        cfg.client_id = oauth::google_client_id().unwrap_or_default().into();
                    }
                    Auth::Google
                };
                self.focus(if self.server.cfg.auth == Auth::Password {
                    "mx_password"
                } else {
                    "root"
                });
            }
            Action::Separate => {
                self.server.cfg.separate_password = !self.server.cfg.separate_password;
                self.set("mx_smtp_password", "", cx);
                self.server.scroll.scroll_to_bottom();
                self.focus(if self.server.cfg.separate_password {
                    "mx_smtp_password"
                } else {
                    "mx_password"
                });
            }
            Action::Append => self.server.cfg.append_sent = !self.server.cfg.append_sent,
            Action::Confirm => self.server.confirmed = !self.server.confirmed,
            #[cfg(feature = "ui-tests")]
            Action::Probe => {
                if let Err(e) = self.submit_account(false, cx) {
                    self.server.result = Some((true, e.to_string()));
                }
            }
            Action::Submit => {
                if let Err(e) = self.submit_account(true, cx) {
                    self.server.result = Some((true, e.to_string()));
                }
            }
            _ => (),
        }
        Ok(())
    }
    fn submit_account(&mut self, save: bool, cx: &mut Context<Self>) -> Result<()> {
        let address = self.get("mx_email", cx).trim().to_lowercase();
        ensure!(
            mime::validate_address(&address) && address == self.server.address,
            "请输入有效的邮箱地址"
        );
        ensure!(
            !self.server.editing || self.account() == address,
            "账号已更改，请重新打开设置"
        );
        let mut cfg = self.read_server(cx);
        ensure!(
            !self.needs_check(&cfg) || self.server.confirmed,
            "请核对收发服务器并勾选确认"
        );
        cfg.normalize(&address)?;
        let credential = match cfg.auth {
            Auth::Google => Credential::Google,
            Auth::Microsoft => Credential::Microsoft,
            Auth::Password => {
                let mut incoming = self.get("mx_password", cx);
                let mut outgoing = self.get("mx_smtp_password", cx);
                if cfg.provider == Provider::Google {
                    let check = |password: &mut String| -> Result<()> {
                        password.retain(|ch| ch != ' ');
                        ensure!(
                            password.len() == 16
                                && password.bytes().all(|c| c.is_ascii_alphanumeric()),
                            "请输入 Google 生成的 16 位应用专用密码"
                        );
                        Ok(())
                    };
                    check(&mut incoming)?;
                    if cfg.separate_password {
                        check(&mut outgoing)?;
                    }
                } else {
                    ensure!(!incoming.is_empty(), "请填写客户端授权码或密码");
                    ensure!(
                        !cfg.separate_password || !outgoing.is_empty(),
                        "请填写 SMTP 密码或授权码"
                    );
                }
                Credential::Password { incoming, outgoing }
            }
        };
        allowed(&cfg, &address)?;
        let key = unique();
        self.server.pending = Some((key.clone(), save));
        self.focus("root");
        runtime::background(self.account().to_owned(), self.tx.clone(), move || {
            let result = mail::connect(&address, cfg, credential, save)
                .map(|_| save.then_some(address))
                .map_err(|e| e.to_string());
            Ok(Event::MailLogin(key, result))
        });
        Ok(())
    }
    pub(super) fn account_result(
        &mut self,
        key: String,
        result: Result<Option<String>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.server.pending.as_ref().is_none_or(|p| p.0 != key) {
            return;
        }
        self.server.pending = None;
        let (bad, note) = match result {
            Ok(Some(address)) => {
                self.close_server(cx);
                self.popup = None;
                self.receive(address.clone(), Event::Connected(address), cx);
                return;
            }
            #[cfg(feature = "ui-tests")]
            Ok(None) => (false, "收发登录验证通过，未发信或保存凭据。".into()),
            #[cfg(not(feature = "ui-tests"))]
            Ok(None) => return,
            Err(e) => (true, e),
        };
        if self.popup == Some(Popup::Server) {
            self.server.result = Some((bad, note));
        } else {
            self.toast(&note, bad, None, cx);
        }
    }
}

fn pill(
    id: impl Into<ElementId>,
    title: &'static str,
    selected: bool,
    choice: Action,
    p: Palette,
    cx: &mut Context<Mailbox>,
) -> Stateful<Div> {
    click(id, action(choice), cx)
        .flex()
        .items_center()
        .justify_center()
        .px(px(11.))
        .h(px(29.))
        .flex_none()
        .rounded(px(9.))
        .bg(rgb(if selected { p.selected } else { p.subtle }))
        .hover(move |d| d.bg(rgb(p.chip)))
        .child(medium(title, 12.5, if selected { p.blue } else { p.muted }))
}
fn check(
    label: &'static str,
    yes: bool,
    a: Action,
    p: Palette,
    cx: &mut Context<Mailbox>,
) -> Stateful<Div> {
    click(label, action(a), cx)
        .flex()
        .items_center()
        .gap(px(7.))
        .py(px(3.))
        .child(icon(
            if yes { "checked" } else { "box" },
            17.,
            if yes { p.blue } else { p.faint },
        ))
        .child(text(label, 12.5, p.ink))
}
impl Mailbox {
    fn server_endpoint(&self, out: bool, cfg: &Config, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let (name, ep, host, port, user, glyph) = if out {
            (
                "SMTP",
                &cfg.outgoing,
                "mx_out_host",
                "mx_out_port",
                "mx_out_user",
                "sent",
            )
        } else {
            (
                cfg.receive.name(),
                &cfg.incoming,
                "mx_in_host",
                "mx_in_port",
                "mx_in_user",
                "inbox",
            )
        };
        let mut panel = col().flex_1().min_w_0().gap(px(7.)).child(
            row()
                .gap(px(7.))
                .child(icon(glyph, 16., p.blue))
                .child(medium(
                    format!("{} · {name}", if out { "发信" } else { "收信" }),
                    13.,
                    p.ink,
                )),
        );
        if self.server.advanced {
            panel =
                panel
                    .child(
                        row()
                            .gap(px(6.))
                            .child(self.input(host, 34.))
                            .child(div().flex_none().w(px(66.)).child(self.input(port, 34.))),
                    )
                    .child(row().gap(px(5.)).children(
                        [Tls::Implicit, Tls::StartTls].into_iter().map(|t| {
                            pill(
                                format!("{name}-{}", t.name()),
                                t.name(),
                                t == ep.tls,
                                Action::Tls(out, t),
                                p,
                                cx,
                            )
                        }),
                    ))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(text("登录名", 12., p.muted).flex_none())
                            .child(self.input(user, 33.)),
                    );
        } else {
            let label = if ep.host.is_empty() {
                "根据邮箱地址填写".to_owned()
            } else {
                format!("{} · {}", ep.host, ep.port)
            };
            panel = panel.child(text(label, 13., p.ink).truncate()).child(text(
                ep.tls.name(),
                12.,
                p.muted,
            ));
        }
        panel
    }
    pub(super) fn server_form(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let f = &self.server;
        let cfg = self.read_server(cx);
        if let Some((_, save)) = &f.pending {
            return col()
                .flex_none()
                .items_center()
                .gap(px(15.))
                .py(px(25.))
                .child(icon("sync", 30., p.blue))
                .child(medium(f.address.clone(), 16., p.ink))
                .child(text(
                    if cfg.auth == Auth::Password {
                        "正在验证收信和发信服务器…"
                    } else {
                        "请在浏览器中完成授权，随后自动验证收发连接。"
                    },
                    14.,
                    p.muted,
                ))
                .child(text(
                    if cfg!(feature = "ui-tests") && !*save {
                        "仅检查登录和收信权限，不发送邮件。"
                    } else {
                        "可关闭此面板。连接成功后会切换到该邮箱。"
                    },
                    12.,
                    p.muted,
                ));
        }
        let known = cfg.provider != Provider::Custom;
        let autolabel = if !f.manual && !known && !f.address.contains('@') {
            "自动识别服务商"
        } else {
            cfg.provider.name()
        };
        let mut body = col().w_full().flex_none().gap(px(11.));
        body = body.child(
            row()
                .gap(px(8.))
                .child(if f.editing {
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap(px(9.))
                        .child(avatar(&f.address, 32.))
                        .child(medium(f.address.clone(), 14., p.ink).truncate())
                } else {
                    self.input("mx_email", 40.)
                })
                .child(
                    click("provider", action(Action::Choose), cx)
                        .flex()
                        .items_center()
                        .justify_between()
                        .flex_none()
                        .px(px(13.))
                        .gap(px(10.))
                        .w(px(165.))
                        .h(px(39.))
                        .bg(rgb(p.chip))
                        .rounded(px(10.))
                        .hover(move |d| d.bg(rgb(p.hover)))
                        .child(medium(autolabel, 13., p.blue))
                        .child(icon(if f.choosing { "up" } else { "chev" }, 15., p.blue)),
                ),
        );
        if f.choosing {
            let mut grid = col().flex_none().gap(px(5.)).child(
                row()
                    .justify_between()
                    .child(text("选择企业邮箱或覆盖自动识别结果", 12., p.muted))
                    .child(button(
                        "恢复自动识别",
                        action(Action::Provider(None)),
                        p,
                        cx,
                    )),
            );
            let choices = Provider::ALL
                .into_iter()
                .filter(|p| {
                    !matches!(p, Provider::Outlook | Provider::Microsoft365)
                        || mail::microsoft_client_id().is_some()
                })
                .collect::<Vec<_>>();
            for group in choices.chunks(4) {
                let mut line = row().gap(px(5.));
                for &provider in group {
                    line = line.child(
                        pill(
                            provider.name(),
                            provider.name(),
                            cfg.provider == provider,
                            Action::Provider(Some(provider)),
                            p,
                            cx,
                        )
                        .flex_1()
                        .min_w_0(),
                    );
                }
                grid = grid.child(line);
            }
            body = body.child(grid);
        }
        if cfg.client_id.is_empty() {
            match cfg.auth {
                Auth::Google => {
                    return body
                        .child(medium("当前版本暂不支持 Google 网页登录", 14., p.ink))
                        .child(text(
                            "如果账号已开启两步验证，可尝试使用应用专用密码。",
                            13.,
                            p.muted,
                        ))
                        .child(text(
                            "请勿在 MailGull 中输入 Google 登录密码。",
                            13.,
                            p.muted,
                        ));
                }
                Auth::Microsoft => {
                    return body
                        .child(medium("当前版本暂不支持 Microsoft 网页登录", 14., p.ink))
                        .child(text(
                            "暂时无法添加此邮箱。你可以输入其他邮箱地址。",
                            13.,
                            p.muted,
                        ));
                }
                Auth::Password => {}
            }
        }
        let imap = cfg.receive == Receive::Imap;
        let mut modes = row().gap(px(6.)).child(pill(
            "imap",
            "IMAP",
            imap,
            Action::Protocol(Receive::Imap),
            p,
            cx,
        ));
        if cfg.provider != Provider::Icloud {
            modes = modes.child(pill(
                "pop3",
                "POP3",
                !imap,
                Action::Protocol(Receive::Pop3),
                p,
                cx,
            ));
        }
        body = body
            .child(
                modes
                    .child(
                        text(
                            if imap {
                                "同步文件夹、已读状态和星标"
                            } else {
                                "只收取邮件，保留服务器原件"
                            },
                            12.,
                            p.muted,
                        )
                        .ml(px(5.)),
                    )
                    .child(spacer())
                    .child(button(
                        if f.advanced {
                            "收起设置"
                        } else {
                            "服务器设置"
                        },
                        action(Action::Advanced),
                        p,
                        cx,
                    )),
            )
            .child(
                row()
                    .items_start()
                    .flex_none()
                    .gap(px(15.))
                    .rounded(px(13.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .p(px(13.))
                    .child(self.server_endpoint(false, &cfg, cx))
                    .child(
                        div()
                            .w(px(1.))
                            .h(px(if f.advanced { 136. } else { 65. }))
                            .bg(rgb(p.border)),
                    )
                    .child(self.server_endpoint(true, &cfg, cx)),
            );
        if f.advanced || cfg.separate_password || (cfg.append_sent && f.address.contains('@')) {
            let line = row()
                .flex_wrap()
                .gap(px(14.))
                .when(imap, |d| {
                    d.child(check(
                        "向已发送文件夹追加副本",
                        cfg.append_sent,
                        Action::Append,
                        p,
                        cx,
                    ))
                })
                .when(cfg.auth == Auth::Password, |d| {
                    d.child(check(
                        "SMTP 使用独立密码",
                        cfg.separate_password,
                        Action::Separate,
                        p,
                        cx,
                    ))
                });
            if imap || cfg.auth == Auth::Password {
                body = body.child(line);
            }
        }
        if self.needs_check(&cfg) && (!f.address.is_empty() || f.manual) {
            body = body.child(check(
                "我已核对收发服务器、端口和登录名",
                f.confirmed,
                Action::Confirm,
                p,
                cx,
            ));
        }
        if cfg.provider == Provider::Google {
            let mut line = row()
                .gap(px(9.))
                .child(medium(
                    if cfg.auth == Auth::Password {
                        "应用专用密码"
                    } else {
                        "通过浏览器登录 Google"
                    },
                    13.,
                    p.ink,
                ))
                .child(spacer());
            if cfg.auth == Auth::Google {
                line = line.child(button(
                    "使用应用专用密码",
                    action(Action::GooglePassword),
                    p,
                    cx,
                ));
            } else {
                line = line.child(button(
                    "获取应用专用密码",
                    action(Action::AppPasswordHelp),
                    p,
                    cx,
                ));
                if !cfg.client_id.is_empty() || oauth::google_client_id().is_some() {
                    line = line.child(button(
                        "使用 Google 网页登录",
                        action(Action::GooglePassword),
                        p,
                        cx,
                    ));
                }
            }
            body = body.child(line);
        }
        match cfg.auth {
            Auth::Microsoft => {
                body = body.child(text(
                    "连接时将在浏览器中打开 Microsoft 登录页。",
                    13.,
                    p.ink,
                ));
            }
            Auth::Google => {}
            Auth::Password => {
                body = body.child(self.field(
                    if cfg.provider == Provider::Icloud || cfg.provider == Provider::Google {
                        "专用密码"
                    } else {
                        "授权码或密码"
                    },
                    "mx_password",
                    38.,
                ));
                if cfg.separate_password {
                    body = body.child(self.field("SMTP 密码", "mx_smtp_password", 38.));
                }
            }
        }
        let hint = if cfg.provider == Provider::Google && cfg.auth == Auth::Password {
            "使用 Google 生成的 16 位应用专用密码，请勿输入 Google 登录密码。"
        } else if !known && !f.manual && !f.address.contains('@') {
            "输入邮箱地址即可在本机识别服务商。企业邮箱可手动选择。"
        } else {
            cfg.provider.hint()
        };
        body = body.child(text(hint, 12.5, p.muted));
        if f.editing {
            body = body.child(text(
                "修改配置需要重新登录。更换收信来源后会保留旧邮件，新来源将重新同步。",
                12.,
                p.muted,
            ));
        }
        body
    }
    pub(super) fn server_footer(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let mut footer = col()
            .flex_none()
            .gap(px(10.))
            .px(px(22.))
            .py(px(14.))
            .border_t_1()
            .border_color(rgb(p.border));
        if let Some((bad, message)) = &self.server.result {
            footer = footer.child(text(
                message.clone(),
                13.,
                if *bad { p.bad } else { p.positive },
            ));
        }
        let mut buttons = row()
            .gap(px(7.))
            .child(icon("local", 17., p.muted))
            .child(text("凭据仅保存到本机钥匙串", 12., p.muted))
            .child(spacer());
        let cfg = &self.server.cfg;
        if self.server.pending.is_some() {
            buttons = buttons.child(button("关闭面板", Act::Close, p, cx));
        } else if cfg.auth == Auth::Password || !cfg.client_id.is_empty() {
            buttons = buttons.child(primary(
                if self.server.editing {
                    "保存更改"
                } else {
                    "连接邮箱"
                },
                action(Action::Submit),
                cx,
            ));
        } else {
            buttons = if cfg.auth == Auth::Google {
                buttons.child(primary(
                    "使用应用专用密码",
                    action(Action::GooglePassword),
                    cx,
                ))
            } else {
                buttons.child(button("返回", Act::Close, p, cx))
            };
        }
        footer.child(buttons)
    }
}
