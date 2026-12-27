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
                p.raw(mail(3).replace("\r\n.line", "\r\n..line").as_bytes());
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
