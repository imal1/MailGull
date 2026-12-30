use super::*;

pub(super) fn envelope(p: &mut Peer) {
    let line = p.line();
    assert!(
        line.starts_with(&format!("MAIL FROM:<{USER}> SIZE=")),
        "{line}"
    );
    p.say("250 sender");
    for name in ["a", "c", "b"] {
        p.expect(&format!("RCPT TO:<{name}@example.test>"));
        p.say("250 recipient");
    }
    p.expect("DATA");
    p.say("354 proceed");
}
pub(super) fn data(p: &mut Peer) -> Vec<u8> {
    let mut full = Vec::new();
    loop {
        let line = p.line();
        if line == "." {
            break;
        }
        if line.starts_with('.') {
            assert!(line.starts_with(".."));
        }
        full.extend_from_slice(line.strip_prefix('.').unwrap_or(&line).as_bytes());
        full.extend_from_slice(b"\r\n");
        assert!(full.len() < 1024 * 1024);
    }
    full
}
#[test]
fn smtp_delivery_uses_envelope_bcc_but_removes_it_from_data() -> Result<()> {
    let (port, h) = fixture(1, |_, s| {
        let mut p = Peer::tls(s);
        p.login_smtp(false, PASSWORD);
        envelope(&mut p);
        let bytes = data(&mut p);
        let sent = crate::mime::parse(&bytes).unwrap();
        assert_eq!(sent.subject, "周会准备");
        assert!(sent.bcc.is_empty());
        assert!(sent.text.replace("\r\n", "\n").contains("\n.\n..begin\n"));
        assert!(!String::from_utf8_lossy(&bytes).contains("b@example.test"));
        p.say("250 2.0.0 accepted");
        p.expect("QUIT");
    });
    let cfg = config(Receive::Imap, 1, port);
    let (db, s) = mailbox(&cfg);
    let later = outbox::schedule(&db, &template(), USER, now() + 800)?;
    assert!(task(&db, &s, &cfg)?.is_none());
    outbox::cancel(&db, later)?;
    outbox::schedule(&db, &template(), USER, now() - 1)?;
    assert_eq!(task(&db, &s, &cfg)?.as_deref(), Some("send"));
    assert!(outbox::list(&db)?.is_empty());
    let ids = Index::load(&db)?.matching_ids(&db, "in:sent bcc:b@example.test")?;
    assert_eq!(ids.len(), 1);
    assert!(db.message(ids[0])?.uid.starts_with("smtp:"));
    assert!(task(&db, &s, &cfg)?.is_none());
    h.join().unwrap();
    let raw = b"Bcc: hidden\r\n\tmore\r\nX: ok\r\nResent-BcC: test\r\n next\r\n\r\nBcc: body";
    assert_eq!(smtp::transport_copy(raw)?, b"X: ok\r\n\r\nBcc: body\r\n");
    Ok(())
}
#[test]
fn smtp_partial_recipient_lost_ack_and_explicit_failures_are_distinct() -> Result<()> {
    let (port, h) = fixture(4, |i, s| {
        let mut p = Peer::tls(s);
        p.login_smtp(false, PASSWORD);
        if i == 0 {
            assert!(p.line().starts_with("MAIL FROM:"));
            p.say("250 ok");
            assert!(p.line().starts_with("RCPT TO:"));
            p.say("250 ok");
            assert!(p.line().starts_with("RCPT TO:"));
            p.say("550 echo-sensitive-output");
            p.expect("RSET");
            return;
        }
        envelope(&mut p);
        data(&mut p);
        if i == 2 {
            p.say("451 Try later")
        }
        if i == 3 {
            p.say("550 Content denied")
        }
    });
    let cfg = config(Receive::Pop3, 1, port);
    for status in ["failed", "verify", "pending", "failed"] {
        let (db, s) = mailbox(&cfg);
        let id = outbox::schedule(&db, &template(), USER, now() - 1)?;
        let err = task(&db, &s, &cfg).unwrap_err().to_string();
        assert!(!err.contains("echo-sensitive-output"));
        let job = &outbox::list(&db)?[0];
        assert_eq!(job.status, status, "{err}");
        assert!(task(&db, &s, &cfg)?.is_none());
        if status == "verify" {
            assert!(outbox::retry(&db, id).is_err());
            assert!(outbox::cancel(&db, id).is_err());
            assert!(!queue::check_uncertain(&db, id)?);
            assert_eq!(outbox::list(&db)?[0].status, "failed");
        }
    }
    h.join().unwrap();
    Ok(())
}

#[test]
fn acknowledged_smtp_index_failure_can_only_retry_local_indexing() -> Result<()> {
    let (port, h) = fixture(1, |_, s| {
        let mut p = Peer::tls(s);
        p.login_smtp(false, PASSWORD);
        envelope(&mut p);
        data(&mut p);
        p.say("250 accepted");
        p.expect("QUIT");
    });
    let cfg = config(Receive::Imap, 1, port);
    let (db, s) = mailbox(&cfg);
    outbox::schedule(&db, &template(), USER, now() - 1)?;
    db.conn.execute_batch("CREATE TRIGGER simulated_full BEFORE INSERT ON mail BEGIN SELECT RAISE(ABORT,'test'); END;")?;
    assert!(task(&db, &s, &cfg).is_err());
    h.join().unwrap();
    assert_eq!(outbox::list(&db)?[0].status, "delivered");
    outbox::reset_interrupted(&db)?;
    db.conn.execute_batch("DROP TRIGGER simulated_full;")?;
    let result = Delivery::default().process(&db, &s, true, || {
        panic!("must not open another SMTP session")
    })?;
    assert_eq!(result.as_deref(), Some("send"));
    assert!(outbox::list(&db)?.is_empty());
    assert_eq!(Index::load(&db)?.matching_ids(&db, "in:sent")?.len(), 1);
    Ok(())
}

#[test]
fn smtp_login_and_oauth_sasl_challenges() -> Result<()> {
    let (port, h) = fixture(4, |i, s| {
        let mut p = Peer::tls(s);
        let expected = STANDARD.encode(format!("user={USER}\x01auth=Bearer {TOKEN}\x01\x01"));
        match i {
            0 => {
                p.say("220 test");
                p.expect("EHLO [127.0.0.1]");
                p.say("250 AUTH LOGIN");
                p.expect("AUTH LOGIN");
                p.say("334 VXNlcg==");
                p.expect(&STANDARD.encode(USER));
                p.say("334 UGFzcw==");
                p.expect(&STANDARD.encode(PASSWORD));
                p.say("235 ok");
                p.expect("QUIT");
            }
            1 => {
                p.say("220 test");
                p.expect("EHLO [127.0.0.1]");
                p.say("250 AUTH XOAUTH2");
                p.expect(&format!("AUTH XOAUTH2 {expected}"));
                p.say("235 ok");
                p.expect("QUIT");
            }
            2 => {
                p.say("+OK");
                p.expect("AUTH XOAUTH2");
                p.say("+");
                p.expect(&expected);
                p.say("+OK");
                p.expect("QUIT");
            }
            _ => {
                p.say("* OK");
                p.imap("CAPABILITY", "* CAPABILITY IMAP4rev1 AUTH=XOAUTH2");
                p.expect("M2 AUTHENTICATE XOAUTH2");
                p.say("+ ");
                p.expect(&expected);
                p.say("M2 OK success");
                p.imap("CAPABILITY", "* CAPABILITY IMAP4rev1");
                p.expect("M4 LOGOUT");
            }
        }
    });
    let cfg = config(Receive::Imap, port, port);
    let mut c = client(&cfg);
    smtp::Smtp::login(&c.login(true))?.quit();
    // Only the scripted peer test supplies dummy tokens, independently of the
    // production OAuth allowlist, which rejects loopback mail hosts.
    c.cfg.auth = Auth::Microsoft;
    c.user_secret = TOKEN.into();
    smtp::Smtp::login(&c.login(true))?.quit();
    pop::Pop::login(&c.login(false))?.quit();
    imap::Imap::login(&c.login(false))?.quit();
    h.join().unwrap();
    Ok(())
}

#[test]
fn pop_uidl_survives_renumbering_uses_filters_and_keeps_local_copies() -> Result<()> {
    let (recv, h) = fixture(3, |i, s| {
        let mut p = Peer::start(s, "pop");
        p.login_pop(true);
        p.expect("STAT");
        p.say("+OK 2 222");
        p.expect("LIST");
        p.say("+OK\r\n1 111\r\n2 111\r\n.");
        p.expect("UIDL");
        match i {
            0 => {
                p.say("+OK\r\n1 key-a\r\n2 key-b\r\n.");
                for j in [2, 1] {
                    p.expect(&format!("RETR {j}"));
                    p.say("+OK");
                    p.raw(mail(j).replace("\r\n.line", "\r\n..line").as_bytes());
                    p.say(".");
                }
            }
            1 => {
                p.say("+OK\r\n1 key-b\r\n2 key-c\r\n.");
                p.expect("RETR 2");
                p.say("+OK");
                let update = format!("Auto-Submitted: auto-generated\r\n{}", mail(3));
                p.raw(update.replace("\r\n.line", "\r\n..line").as_bytes());
                p.say(".");
            }
            _ => {
                p.say("+OK\r\n1 key-b\r\n2 key-c\r\n.");
            }
        }
        p.expect("QUIT");
    });
    let mut cfg = config(Receive::Pop3, recv, 465);
    cfg.incoming.tls = Tls::StartTls;
    let (db, mut s) = mailbox(&cfg);
    s.filters.push(Rule {
        query: "subject:Reports".into(),
        changes: Delta::new(&["STARRED"], &[]),
        ..Rule::default()
    });
    db.save_settings(&s)?;
    for (i, n) in [2, 1, 0].into_iter().enumerate() {
        let result = sync::run(&db, &client(&cfg), |_| true)?;
        assert_eq!(result.full, i == 0);
        assert_eq!(result.added, n);
    }
    h.join().unwrap();
    let ids = Index::load(&db)?.matching_ids(&db, "is:starred 发票")?;
    assert_eq!(ids.len(), 3);
    assert_eq!(
        Index::load(&db)?.matching_ids(&db, "in:inbox category:updates is:starred")?,
        [3]
    );
    assert!(db.message(ids[0])?.text.contains(".line test"));
    assert!(db.ids("SELECT id FROM work", [])?.is_empty());
    Ok(())
}

#[test]
fn pop_without_uidl_header_or_content_fallback_and_corrupt_snapshot() -> Result<()> {
    let (recv, h) = fixture(4, |i, s| {
        let mut p = Peer::tls(s);
        p.login_pop(false);
        p.expect("STAT");
        p.say("+OK 1 111");
        p.expect("LIST");
        p.say("+OK\r\n1 111\r\n.");
        p.expect("UIDL");
        if i == 3 {
            p.say("+OK\r\n2 missing\r\n.");
            return;
        }
        p.say("-ERR no uidl");
        p.expect("TOP 1 0");
        if i == 2 {
            p.say("-ERR no TOP")
        } else {
            p.say("+OK\r\nMessage-ID: <m1@example.test>\r\n\r\n.")
        }
        if i != 1 {
            p.expect("RETR 1");
            p.say("+OK");
            p.raw(mail(if i == 0 { 1 } else { 2 }).as_bytes());
            p.say(".");
        }
        p.expect("QUIT");
    });
    let cfg = config(Receive::Pop3, recv, 465);
    let (db, _) = mailbox(&cfg);
    for n in [1, 0, 1] {
        assert_eq!(sync::run(&db, &client(&cfg), |_| true)?.added, n);
    }
    assert!(sync::run(&db, &client(&cfg), |_| true).is_err());
    assert_eq!(
        Index::load(&db)?
            .page(&db, "发票", Sort::Recent, 0, 50)?
            .total,
        2
    );
    h.join().unwrap();
    Ok(())
}

#[test]
fn pending_server_actions_can_be_abandoned_without_dropping_deliveries() -> Result<()> {
    let cfg = config(Receive::Imap, 993, 465);
    let (db, s) = mailbox(&cfg);
    let send_id = outbox::schedule(&db, &template(), USER, now())?;
    let flags = db.enqueue("labels", "imap:42", now(), "{}")?;
    let copy = db.enqueue("append", "draft@x.test", now(), "")?;
    assert!(keep_local(&db, flags).is_err());
    db.conn
        .execute("UPDATE work SET status='failed',error='test'", [])?;
    assert!(keep_local(&db, send_id).is_err());
    keep_local(&db, flags)?;
    keep_local(&db, copy)?;
    assert_eq!(outbox::list(&db)?.len(), 1);
    outbox::retry(&db, send_id)?;
    let failed = Delivery::default().process(&db, &s, true, || {
        Err(std::io::Error::from(std::io::ErrorKind::HostUnreachable).into())
    });
    assert!(failed.is_err());
    assert_eq!(outbox::list(&db)?[0].status, "offline");
    assert!(keep_local(&db, send_id).is_err());
    let d = outbox::cancel(&db, send_id)?;
    assert_eq!(d.subject, template().subject);
    assert_eq!(db.drafts()?.len(), 1);
    Ok(())
}

#[test]
fn early_server_filing_keeps_private_bcc_and_never_repeats_smtp_or_append() -> Result<()> {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let mut cfg = config(Receive::Imap, 993, 465);
    cfg.append_sent = true;
    let (db, s) = mailbox(&cfg);
    let mut draft = template();
    let file = std::env::temp_dir().join(format!("{}-发票.bin", unique()));
    let contents = b"\0\x01\xff";
    fs::write(&file, contents)?;
    draft.files.push(file.clone());
    let job = outbox::schedule(&db, &draft, USER, now())?;
    fs::remove_file(file)?;
    let encoded: String = db.conn.query_row(
        "UPDATE work SET status='delivered' WHERE id=? RETURNING json_extract(data,'$.raw')",
        [job],
        |r| r.get(0),
    )?;
    let raw = smtp::transport_copy(&URL_SAFE_NO_PAD.decode(encoded)?)?;
    let mut remote = crate::mime::parse(&raw)?;
    assert!(remote.bcc.is_empty() && !remote.headers.contains_key("bcc"));
    remote.uid = "imap:early".to_owned();
    remote.labels = vec!["SENT".into(), "local:keep".into()];
    let id = db.upsert(&remote)?;
    let mut delivery = Delivery::default();
    let mut other = s.clone();
    other.account = "another@example.test".into();
    assert!(
        delivery
            .process(&db, &other, true, || panic!("wrong account"))
            .is_err()
    );
    assert_eq!(
        delivery
            .process(&db, &s, true, || panic!("duplicate send"))?
            .as_deref(),
        Some("send")
    );
    assert!(db.ids("SELECT id FROM work", [])?.is_empty());
    assert_eq!(db.ids("SELECT id FROM mail", [])?, [id]);
    assert!(db.message(id)?.labels.contains(&"local:keep".to_string()));
    assert_eq!(db.attachment(id, 0)?, contents);
    assert_eq!(
        Index::load(&db)?.matching_ids(&db, "in:sent bcc:b@example.test")?,
        [id]
    );
    Ok(())
}

#[test]
fn smtp_extensions_are_negotiated_before_international_or_large_mail() -> Result<()> {
    let raw = format!("Subject: 你好\r\n\r\n{}", ".正文\r\n".repeat(9000));
    let expected = raw.clone();
    let (port, h) = fixture(2, move |i, s| {
        let mut p = Peer::tls(s);
        p.say("220 hello");
        p.expect("EHLO [127.0.0.1]");
        if i == 0 {
            p.say("250-SIZE 10\r\n250 AUTH PLAIN");
        } else {
            p.say("250-SMTPUTF8\r\n250-8BITMIME\r\n250 AUTH PLAIN");
        }
        let token = STANDARD.encode(format!("\0{USER}\0{PASSWORD}"));
        p.expect(&format!("AUTH PLAIN {token}"));
        p.say("334 continue");
        p.expect(&token);
        p.say("235 ready");
        if i == 1 {
            p.expect(&format!("MAIL FROM:<{USER}> SMTPUTF8 BODY=8BITMIME"));
            p.say("250 OK");
            p.expect("RCPT TO:<recipient@example.test>");
            p.say("250 OK");
            p.expect("DATA");
            p.say("354 start");
            assert_eq!(data(&mut p), expected.as_bytes());
            p.say("250 sent");
        }
        p.expect("QUIT");
    });
    let c = client(&config(Receive::Pop3, 995, port));
    let draft = Draft {
        to: "recipient@example.test".into(),
        ..Draft::blank()
    };
    let mut smtp = smtp::Smtp::login(&c.login(true))?;
    let mut uncertain = false;
    for (body, reason) in [
        (&raw[..], "国际化"),
        ("Subject: x\r\n\r\n正文", "8 位"),
        ("Subject: x\r\n\r\nmessage", "上限"),
    ] {
        let e = smtp
            .deliver(USER, &draft, body.as_bytes(), &mut uncertain)
            .unwrap_err();
        assert!(e.to_string().contains(reason), "{e}");
        assert!(!uncertain);
    }
    assert!(
        smtp.deliver(USER, &Draft::blank(), b"", &mut uncertain)
            .is_err()
    );
    assert!(smtp::transport_copy(b"x:\r\n\r\n\0").is_err());
    smtp.quit();
    let mut smtp = smtp::Smtp::login(&c.login(true))?;
    smtp.deliver(USER, &draft, raw.as_bytes(), &mut uncertain)?;
    smtp.quit();
    h.join().unwrap();
    Ok(())
}

#[test]
fn rejected_oauth_challenges_and_malformed_smtp_never_expose_the_token() {
    let (port, h) = fixture(6, |i, s| {
        let mut p = Peer::tls(s);
        match i {
            0 => p.say("220?bad separator"),
            1 => p.say("421 try later"),
            2 | 3 => {
                p.say("220 ready");
                p.expect("EHLO [127.0.0.1]");
                if i == 2 {
                    p.say("250 AUTH PLAIN");
                    return;
                }
                p.say("250 AUTH XOAUTH2");
                assert!(p.line().starts_with("AUTH XOAUTH2 "));
                p.say("334 continue");
                p.expect("");
                p.say(&format!("535 {TOKEN}"));
            }
            4 => {
                p.say("+OK");
                p.expect("AUTH XOAUTH2");
                p.say("-ERR unsupported");
            }
            _ => {
                p.say("+OK");
                assert!(p.line().starts_with("AUTH XOAUTH2 "));
                p.say("+ challenge");
                p.expect("");
                p.say(&format!("-ERR {TOKEN}"));
            }
        }
    });
    let mut c = client(&config(Receive::Pop3, port, port));
    c.cfg.auth = Auth::Microsoft;
    c.user_secret = TOKEN.into();
    for i in 0..4 {
        let e = smtp::Smtp::login(&c.login(true)).err().unwrap();
        assert!(!format!("{e:#}").contains(TOKEN));
        if i == 1 {
            assert!(
                e.downcast_ref::<smtp::Temporary>()
                    .unwrap()
                    .to_string()
                    .contains("421")
            );
        }
    }
    for auth in [Auth::Microsoft, Auth::Google] {
        c.cfg.auth = auth;
        let e = pop::Pop::login(&c.login(false)).err().unwrap();
        assert!(!format!("{e:#}").contains(TOKEN));
    }
    h.join().unwrap();
}

#[test]
fn pop_rejects_conflicting_indices_and_skips_oversize_messages() -> Result<()> {
    let (port, h) = fixture(5, |i, s| {
        let mut p = Peer::tls(s);
        p.login_pop(false);
        p.expect("STAT");
        if i == 0 {
            p.say("+OK 0 0");
            p.expect("QUIT");
            return;
        }
        p.say("+OK 2 300");
        p.expect("LIST");
        if i == 1 {
            p.say("+OK\r\n1 50\r\n1 60\r\n.");
            return;
        }
        p.say("+OK\r\n1 100\r\n2 67108865\r\n.");
        p.expect("UIDL");
        if i == 2 {
            p.say("+OK\r\n1 X\r\n2 X\r\n.");
            return;
        }
        p.say("+OK\r\n1 X\r\n2 Y\r\n.");
        p.expect("RETR 1");
        if i == 3 {
            p.say("+OK\r\n.");
            return;
        }
        p.say("+OK\r\nSubject: test\r\n\r\nHello\r\n.");
        p.expect("QUIT");
    });
    let cfg = config(Receive::Pop3, port, 465);
    let c = client(&cfg);
    let (db, _) = mailbox(&cfg);
    assert_eq!(sync::run(&db, &c, |_| true)?.checked, 0);
    for _ in 0..3 {
        assert!(sync::run(&db, &c, |_| true).is_err());
    }
    let stats = sync::run(&db, &c, |_| true)?;
    assert_eq!(stats.skipped, 1);
    assert_eq!(db.message(1)?.subject, "test");
    h.join().unwrap();
    Ok(())
}

#[test]
fn wire_rejects_plain_authentication_command_injection_and_abrupt_eof() -> Result<()> {
    let (port, h) = fixture(2, |i, s| {
        if i == 0 {
            let mut bytes = Vec::new();
            s.shutdown(std::net::Shutdown::Write).unwrap();
            (&s).read_to_end(&mut bytes).unwrap();
            assert!(bytes.is_empty());
        } else {
            Peer::tls(s).say("encrypted");
        }
    });
    let mut c = client(&config(Receive::Pop3, port, 465));
    c.cfg.incoming.tls = Tls::StartTls;
    let mut w = wire::Wire::connect(&c.login(false))?;
    for value in ["PASS secret", "STLS\r\nPASS secret", "STLS\0"] {
        assert!(w.command(value).is_err());
    }
    assert!(w.write(b"secret").is_err());
    assert!(wire::is_offline(&w.line().unwrap_err()));
    drop(w);
    c.cfg.incoming.tls = Tls::Implicit;
    let mut w = wire::Wire::connect(&c.login(false))?;
    assert_eq!(w.line()?, "encrypted");
    assert!(w.upgrade(&c.login(false)).is_err());
    h.join().unwrap();
    assert!(wire::Wire::connect(&c.login(false)).is_err());
    for (status, offline) in [(-1009, true), (-1001, false)] {
        let e = crate::native::TransportFailure(status);
        assert!(e.to_string().contains(&status.to_string()));
        assert_eq!(wire::is_offline(&e.into()), offline);
    }
    Ok(())
}

#[test]
fn lost_ack_can_be_resolved_exactly_once_from_an_existing_sent_copy() -> Result<()> {
    let cfg = config(Receive::Imap, 993, 465);
    let (db, s) = mailbox(&cfg);
    let id = outbox::schedule(&db, &template(), USER, now())?;
    let mid: String = db.conn.query_row(
        "UPDATE work SET status='verify' WHERE id=? RETURNING uid",
        [id],
        |r| r.get(0),
    )?;
    let cached = Message {
        uid: "imap:already-delivered".into(),
        thread: "sent".into(),
        rfc_id: mid,
        from: USER.into(),
        labels: vec!["SENT".into()],
        ..Default::default()
    };
    let row = db.upsert(&cached)?;
    assert!(check_uncertain(&db, id)?);
    assert_eq!(db.ids("SELECT id FROM mail", [])?, [row]);
    assert!(db.message(row)?.bcc.contains("b@example.test"));
    assert!(check_uncertain(&db, id).is_err());
    assert!(
        Delivery::default()
            .process(&db, &s, true, || panic!("duplicate SMTP submission"))?
            .is_none()
    );
    Ok(())
}

#[test]
fn stale_configuration_wrong_login_and_remote_draft_block_delivery_before_smtp() -> Result<()> {
    for i in 0..3 {
        let cfg = config(Receive::Pop3, 995, 465);
        let (db, mut s) = mailbox(&cfg);
        let mut draft = template();
        let mut login = client(&cfg);
        match i {
            0 => s.account = "other@example.test".into(),
            1 => login.account = "other@example.test".into(),
            _ => draft.gmail_version = "remote-id".into(),
        }
        outbox::schedule(&db, &draft, USER, now())?;
        assert!(
            Delivery::default()
                .process(&db, &s, true, || Ok(login))
                .is_err()
        );
        let pending = outbox::list(&db)?;
        assert_eq!(pending[0].status, "failed");
        assert!(
            pending[0]
                .error
                .contains(["配置已更改", "身份不符", "Gmail 草稿"][i])
        );
    }
    Ok(())
}

#[test]
fn login_identity_encryption_ports_and_sync_account_are_checked() -> Result<()> {
    assert_eq!(Tls::StartTls.port(Some(Receive::Imap)), 143);
    assert_eq!(Tls::StartTls.port(Some(Receive::Pop3)), 110);
    let mut cfg = config(Receive::Imap, 993, 465);
    assert!(cfg.normalize("DEMO@mailgull.test").is_err());
    cfg.separate_password = true;
    assert!(Client::new(USER, cfg.clone(), PASSWORD.into(), String::new()).is_err());
    cfg.incoming.login = " ".into();
    assert!(cfg.normalize(USER).is_err());
    let mut apple = Provider::Icloud.config(USER, Receive::Imap);
    apple.receive = Receive::Pop3;
    assert!(apple.normalize(USER).is_err());
    let mut google = Provider::Google.config(USER, Receive::Imap);
    assert!(google.normalize(USER).is_err());
    let mut ms = Provider::Outlook.config(USER, Receive::Imap);
    ms.tenant.clear();
    ms.client_id = "12345678-1234-1234-1234-123456789abc".into();
    ms.normalize(USER)?;
    assert_eq!(ms.tenant, "common");
    ms.outgoing.login = "other@example.test".into();
    assert!(ms.normalize(USER).is_err());
    let (db, _) = mailbox(&apple);
    assert!(sync::run(&db, &client(&ms), |_| true).is_err());
    let stats = Stats::from(crate::gmail::SyncStats {
        added: 3,
        checked: 8,
        full: true,
    });
    assert_eq!(
        (stats.added, stats.checked, stats.skipped, stats.full),
        (3, 8, 0, true)
    );
    Ok(())
}
