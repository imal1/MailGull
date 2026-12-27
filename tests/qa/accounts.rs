use super::*;
use crate::ui::account::Action;
use mail::{Auth, Provider, Receive, Tls};

fn choose(window: Handle, a: Action, cx: &mut AsyncApp) -> Result<()> {
    action(window, Act::Server(a), cx)
}
fn edit(window: Handle, name: &str, value: &str, cx: &mut AsyncApp) -> Result<()> {
    window.update(cx, |app, _, cx| {
        app.set(name, value, cx);
        app.edited(name, cx);
    })?;
    Ok(())
}

pub(super) fn narrow(window: Handle, cx: &mut AsyncApp) -> Result<()> {
    choose(window, Action::New, cx)?;
    edit(window, "mx_email", "zhou@company.example", cx)?;
    choose(window, Action::Provider(Some(Provider::Netease)), cx)?;
    choose(window, Action::Advanced, cx)?;
    choose(window, Action::Separate, cx)?;
    render(window, Some("mail-narrow"), cx)?;
    action(window, Act::Close, cx)?;
    Ok(())
}

pub(super) fn forms(window: Handle, cx: &mut AsyncApp) -> Result<()> {
    let handle: AnyWindowHandle = window.into();
    action(window, Act::Toggle(Popup::Accounts), cx)?;
    render(window, Some("accounts"), cx)?;
    choose(window, Action::New, cx)?;
    render(window, None, cx)?;
    edit(window, "mx_email", "liuyun@qq.com", cx)?;
    render(window, None, cx)?;
    handle.update(cx, |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("tab").unwrap(), cx)
    })?;
    render(window, None, cx)?;
    window.update(cx, |app, w, cx| {
        let cfg = app.read_server(cx);
        ensure!(
            cfg.provider == Provider::Qq && cfg.incoming.port == 993 && cfg.outgoing.port == 465
        );
        let field = app.editors["mx_password"].read(cx);
        ensure!(
            field.focus.is_focused(w) && field.secret,
            "password tab order or masking"
        );
        Ok::<_, anyhow::Error>(())
    })??;
    edit(window, "mx_password", "dummy-credential", cx)?;
    render(window, Some("mail-qq"), cx)?;
    choose(window, Action::Choose, cx)?;
    render(window, Some("mail-providers"), cx)?;
    choose(window, Action::Provider(Some(Provider::Custom)), cx)?;
    edit(window, "mx_email", "liuyun@studio.example", cx)?;
    choose(window, Action::Protocol(Receive::Pop3), cx)?;
    choose(window, Action::Tls(true, Tls::StartTls), cx)?;
    choose(window, Action::Separate, cx)?;
    edit(window, "mx_in_host", "mail.studio.example", cx)?;
    edit(window, "mx_out_host", "mail.studio.example", cx)?;
    edit(window, "mx_out_port", "1587", cx)?;
    edit(window, "mx_out_user", "liuyun", cx)?;
    window.update(cx, |app, _, cx| {
        let cfg = app.read_server(cx);
        ensure!(
            cfg.provider == Provider::Custom
                && cfg.receive == Receive::Pop3
                && cfg.incoming.port == 995
                && cfg.outgoing.port == 1587
                && cfg.outgoing.login == "liuyun"
        );
        ensure!(cfg.separate_password && app.editors["mx_smtp_password"].read(cx).secret);
        ensure!(
            app.get("mx_password", cx).is_empty(),
            "credential crossed a server boundary"
        );
        Ok::<_, anyhow::Error>(())
    })??;
    edit(window, "mx_password", "fixture-not-real", cx)?;
    edit(window, "mx_smtp_password", "fixture-not-real", cx)?;
    choose(window, Action::Submit(false), cx)?;
    ensure!(window.update(cx, |app, _, _| {
        app.server
            .result
            .as_ref()
            .is_some_and(|(bad, why)| *bad && why.contains("核对"))
    })?);
    choose(window, Action::Confirm, cx)?;
    render(window, Some("mail-custom"), cx)?;
    edit(window, "mx_out_host", "other.studio.example", cx)?;
    ensure!(
        window.update(cx, |app, _, cx| app.get("mx_password", cx).is_empty()
            && app.get("mx_smtp_password", cx).is_empty())?
    );
    choose(window, Action::Provider(None), cx)?;
    choose(window, Action::Protocol(Receive::Imap), cx)?;
    edit(window, "mx_email", "user@outlook.com", cx)?;
    edit(window, "mx_client", "invalid", cx)?;
    choose(window, Action::Submit(false), cx)?;
    ensure!(window.update(cx, |app, _, cx| {
        app.read_server(cx).auth == Auth::Microsoft
            && app
                .server
                .result
                .as_ref()
                .is_some_and(|(bad, why)| *bad && why.contains("客户端 ID"))
    })?);
    edit(window, "mx_client", "", cx)?;
    render(window, Some("mail-outlook"), cx)?;
    edit(window, "mx_email", "user@icloud.com", cx)?;
    choose(window, Action::Protocol(Receive::Pop3), cx)?;
    ensure!(window.update(cx, |app, _, cx| app.read_server(cx).receive
        == Receive::Imap
        && app.get("mx_in_user", cx) == "user")?);
    edit(window, "mx_email", "user@gmail.com", cx)?;
    ensure!(window.update(cx, |app, _, cx| app.read_server(cx).auth == Auth::Google)?);
    choose(window, Action::GooglePassword, cx)?;
    ensure!(window.update(cx, |app, _, cx| app.read_server(cx).auth == Auth::Password)?);
    edit(window, "mx_password", "dummy-credential", cx)?;
    render(window, None, cx)?;
    handle.update(cx, |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("escape").unwrap(), cx)
    })?;
    ensure!(window.update(cx, |app, _, _| app.popup.is_none()
        && !app.editors.keys().any(|s| s.starts_with("mx_")))?);
    action(window, Act::ToggleSetting("dark"), cx)?;
    choose(window, Action::New, cx)?;
    edit(window, "mx_email", "user@icloud.com", cx)?;
    render(window, Some("mail-dark"), cx)?;
    action(window, Act::Close, cx)?;
    action(window, Act::ToggleSetting("dark"), cx)?;
    Ok(())
}

pub(super) async fn lifecycle(window: Handle, cx: &mut AsyncApp) -> Result<usize> {
    let Ok(value) = std::env::var("MAILGULL_QA_PORTS") else {
        return Ok(0);
    };
    let ports: BTreeMap<String, u16> = serde_json::from_str(&value)?;
    let move_test = ports.contains_key("WITH_MOVE");
    let base_count = window.update(cx, |app, _, _| app.directory.accounts.len())?;
    for (name, address, query) in [
        ("IMAP", "imap@example.test", "春季样刊"),
        ("POP", "pop@example.test", "阅读清单"),
    ] {
        let imap = name == "IMAP";
        choose(window, Action::New, cx)?;
        edit(window, "mx_email", address, cx)?;
        choose(window, Action::Provider(Some(Provider::Custom)), cx)?;
        if imap {
            choose(window, Action::Append, cx)?;
        } else {
            choose(window, Action::Protocol(Receive::Pop3), cx)?;
        }
        choose(
            window,
            Action::Tls(!ports.contains_key("UPGRADE_INCOMING"), Tls::StartTls),
            cx,
        )?;
        for (k, v) in [
            ("mx_in_host", "127.0.0.1"),
            ("mx_out_host", "127.0.0.1"),
            ("mx_in_port", &ports[name].to_string()),
            ("mx_out_port", &ports["SMTP"].to_string()),
            ("mx_password", "test-login-only"),
        ] {
            edit(window, k, v, cx)?;
        }
        choose(window, Action::Confirm, cx)?;
        choose(window, Action::Submit(false), cx)?;
        wait_for(window, cx, "probe result", |app| {
            app.server.pending.is_none()
        })
        .await?;
        window.update(cx, |app, _, _| {
            let success = app.server.result.as_ref().context("missing probe result")?;
            ensure!(!success.0, "probe status {}", success.1);
            ensure!(
                !account_path(address).exists()
                    && !app.directory.accounts.iter().any(|s| s == address),
                "probe created an account"
            );
            Ok::<_, anyhow::Error>(())
        })??;
        choose(window, Action::Submit(true), cx)?;
        wait_for(window, cx, "connect and select", |app| {
            app.account() == address || app.server.result.is_some()
        })
        .await?;
        window.update(cx, |app, _, cx| {
            ensure!(
                app.account() == address,
                "connection error {:?}",
                app.server.result
            );
            ensure!(app.remote() && !app.gmail() && app.remote_flags() == imap);
            ensure!(app.get("mx_password", cx).is_empty() && app.popup.is_none());
            Ok::<_, anyhow::Error>(())
        })??;
        wait_for(window, cx, "initial delivery", |app| {
            !app.page.rows.is_empty()
        })
        .await?;
        action(
            window,
            Act::ChooseQuery(format!(
                "from:reader@example.test has:attachment filename:bin {query}"
            )),
            cx,
        )?;
        wait_for(window, cx, "indexed title", |app| {
            !app.searching && app.page.rows.len() == 1
        })
        .await?;
        let tid = window.update(cx, |app, _, _| app.page.rows[0].tid)?;
        action(window, Act::Open(tid), cx)?;
        let id = window.update(cx, |app, _, _| app.reader.messages[0].id)?;
        window.update(cx, |app, _, _| {
            let msg = app.db.message(id)?;
            ensure!(
                msg.html.contains("邮件资料")
                    && msg.parts.len() == 1
                    && msg.parts[0].name == "中文附件.bin",
                "missing HTML alternative or attachment metadata"
            );
            ensure!(
                app.db.attachment(id, 0)? == b"\x00\x01\xfe\xff\r\n.\r\nMailGull\x00",
                "attachment content mismatch"
            );
            Ok::<_, anyhow::Error>(())
        })??;
        action(window, Act::Star(id, 0), cx)?;
        if !imap {
            ensure!(
                window.update(cx, |app, _, _| app
                    .db
                    .ids("SELECT id FROM work", [])
                    .unwrap()
                    .is_empty())?,
                "POP generated remote flags"
            );
        }
        wait_for(window, cx, "flag delivery", |app| {
            app.db.ids("SELECT id FROM work", []).unwrap().is_empty()
        })
        .await?;
        action(window, Act::Refresh, cx)?;
        wait_for(window, cx, "incremental sync", |app| {
            app.status.starts_with("已同步")
        })
        .await?;
        window.update(cx, |app, _, _| {
            let m = app.db.message(id)?;
            ensure!(
                !m.has(UNREAD) && m.has(STAR) && m.subject.contains(query),
                "state lost"
            );
            ensure!(
                app.db.ids("SELECT id FROM mail", [])?.len() == 1,
                "duplicate message or cross-account leak"
            );
            Ok::<_, anyhow::Error>(())
        })??;
        if imap && move_test {
            let destination = window
                .update(cx, |app, _, _| {
                    app.destinations
                        .iter()
                        .find(|(_, label)| label == "服务器/项目/设计")
                        .map(|(role, _)| role.clone())
                })?
                .context("missing server folder")?;
            action(window, Act::Toggle(Popup::More), cx)?;
            action(window, Act::Toggle(Popup::MoveFolder), cx)?;
            render(window, Some("mail-folders"), cx)?;
            action(window, Act::MoveTo(destination.clone()), cx)?;
            wait_for(window, cx, "IMAP MOVE", |app| {
                app.db.ids("SELECT rid FROM imap_items", []).unwrap() == [42]
                    && app.db.ids("SELECT id FROM work", []).unwrap().is_empty()
            })
            .await?;
            action(
                window,
                Act::ChooseQuery("label:服务器/项目/设计 is:starred".into()),
                cx,
            )?;
            wait_for(window, cx, "search moved mail", |app| {
                !app.searching && app.page.rows.len() == 1
            })
            .await?;
            action(window, Act::Open(tid), cx)?;
            action(window, Act::Mark("inbox".into()), cx)?;
            wait_for(window, cx, "IMAP MOVE back", |app| {
                app.db.ids("SELECT rid FROM imap_items", []).unwrap() == [43]
                    && app.db.ids("SELECT id FROM work", []).unwrap().is_empty()
            })
            .await?;
            let restored = window.update(cx, |app, _, _| app.db.message(id))??;
            ensure!(
                restored.has(INBOX)
                    && restored.has(STAR)
                    && !restored.labels.contains(&destination),
                "folder role drift"
            );
        }
        action(window, Act::Screen(Screen::Settings), cx)?;
        if imap {
            render(window, Some("mail-configured"), cx)?;
        }
        choose(window, Action::Edit, cx)?;
        ensure!(window.update(cx, |app, _, cx| app.server.editing
            && app.get("mx_password", cx).is_empty()
            && app.read_server(cx).incoming.port == ports[name])?);
        action(window, Act::Close, cx)?;
        choose(window, Action::TestSaved, cx)?;
        wait_for(window, cx, "probe saved", |app| {
            app.banner
                .as_ref()
                .is_some_and(|b| b.message.contains("均通过"))
        })
        .await?;
        action(
            window,
            Act::ChooseQuery(format!("from:reader@example.test {query}")),
            cx,
        )?;
        wait_for(window, cx, "source to reply or forward", |app| {
            !app.searching && app.page.rows.len() == 1
        })
        .await?;
        action(window, Act::Open(tid), cx)?;
        action(window, Act::ReplyMessage(id, imap, !imap), cx)?;
        window.update(cx, |app, _, cx| {
            if imap {
                ensure!(
                    app.get("to", cx).contains("receiver@example.test")
                        && app.get("cc", cx).is_empty(),
                    "Reply-To or self-exclusion lost"
                );
            } else {
                ensure!(
                    app.draft.as_ref().is_some_and(|d| d.files.len() == 1),
                    "missing forwarded attachment"
                );
                app.set("to", "receiver@example.test", cx);
            }
            app.set("bcc", "hidden@example.test", cx);
            app.set("subject", "本机回环发送", cx);
            app.set("body", "本机回环正文", cx);
            app.settings.undo = 0;
            Ok::<_, anyhow::Error>(())
        })??;
        action(window, Act::Send(false), cx)?;
        wait_for(window, cx, "SMTP received", |app| {
            app.queue.is_empty()
                && app
                    .db
                    .ids("SELECT id FROM mail WHERE uid LIKE 'smtp:%'", [])
                    .unwrap()
                    .len()
                    == 1
        })
        .await?;
        action(window, Act::ChooseQuery("in:sent 本机回环正文".into()), cx)?;
        wait_for(window, cx, "private sent copy", |app| {
            !app.searching && app.page.rows.len() == 1
        })
        .await?;
        window.update(cx, |app, _, _| {
            let row = &app.page.rows[0];
            let sent = app.db.message(row.id)?;
            ensure!(
                sent.uid.starts_with("smtp:")
                    && sent.has(SENT)
                    && sent.bcc == "hidden@example.test",
                "missing private sent copy"
            );
            let original = app.db.message(id)?;
            ensure!(
                original.bcc.is_empty() && original.has(STAR),
                "rewrote the incoming message"
            );
            if imap {
                ensure!(
                    row.star_id == id && row.tid == tid && row.count == 2,
                    "reply did not join the source thread"
                );
                ensure!(
                    sent.headers
                        .get("in-reply-to")
                        .is_some_and(|h| h.contains(&original.rfc_id)),
                    "reply header missing"
                );
            } else {
                ensure!(
                    row.tid != tid
                        && sent.parts.len() == 1
                        && app.db.attachment(sent.id, 0)? == app.db.attachment(original.id, 0)?,
                    "bad forward copy"
                );
            }
            Ok::<_, anyhow::Error>(())
        })??;
        if !imap {
            render(window, Some("mail-sent"), cx)?;
        }
    }
    ensure!(window.update(cx, |app, _, _| app.directory.accounts.len()
        == base_count + 2)?);
    for address in ["imap@example.test", "pop@example.test"] {
        action(window, Act::Switch(address.into()), cx)?;
        wait_for(window, cx, "switch protocol account", |app| {
            !app.searching && app.page.rows.len() == 1
        })
        .await?;
        let settings = window.update(cx, |app, _, _| app.settings.clone())?;
        action(window, Act::Toggle(Popup::Disconnect), cx)?;
        action(window, Act::Disconnect, cx)?;
        ensure!(window.update(cx, |app, _, _| app.account() == LOCAL
            && !app.directory.accounts.iter().any(|s| s == address))?);
        ensure!(
            mail::test_saved(&settings).is_err_and(|e| e.to_string().contains("凭据")),
            "credentials survived logout"
        );
        ensure!(
            runtime::open_account(address)?
                .ids("SELECT id FROM mail", [])?
                .len()
                == 2,
            "disconnect deleted mail"
        );
    }
    Ok(2 + usize::from(move_test))
}
