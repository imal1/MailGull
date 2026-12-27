use super::*;
const LIST: &str = "LIST \"\" \"*\"";
const ALL: &str = "UID FETCH 1:* (UID FLAGS RFC822.SIZE)";
const INBOX: &str = "* LIST (\\HasNoChildren) \"/\" \"INBOX\"";
impl Peer {
    fn select_box(&mut self, name: &str, count: usize, epoch: u32, seq: u32) {
        self.imap(&format!("EXAMINE \"{name}\" (CONDSTORE)"),&format!("* {count} EXISTS\r\n* OK [UIDVALIDITY {epoch}] uid\r\n* OK [HIGHESTMODSEQ {seq}] modseq"));
    }
    fn body(&mut self, uid: u32, raw: &str, flags: &str) {
        self.imap(
            &format!("UID FETCH {uid} (UID FLAGS BODY.PEEK[])"),
            &format!(
                "* 1 FETCH (FLAGS ({flags}) BODY[] {{{}}}\r\n{raw} UID {uid})",
                raw.len()
            ),
        );
    }
    fn bye(&mut self) {
        assert!(self.line().ends_with(" LOGOUT"));
    }
}
#[test]
fn condstore_changed_flags_replay_uidvalidity_and_interrupted_deletions() -> Result<()> {
    let (port, h) = fixture(6, |i, s| {
        let mut p = Peer::tls(s);
        p.login_imap(false);
        p.imap(LIST, INBOX);
        match i {
            0 => {
                p.select_box("INBOX", 2, 1, 5);
                p.imap(ALL,"* 1 FETCH (UID 11 FLAGS () RFC822.SIZE 400)\r\n* 2 FETCH (UID 12 RFC822.SIZE 241 FLAGS (\\Seen))");
                let (a, b) = (mail(1), mail(2));
                p.imap("UID FETCH 12,11 (UID FLAGS BODY.PEEK[])",&format!(
                    "* 1 FETCH (UID 11 FLAGS () BODY[] {{{}}}\r\n{a})\r\n* 2 FETCH (BODY[] {{{}}}\r\n{b} UID 12 FLAGS (\\Seen))",a.len(),b.len()));
            }
            1 => {
                p.select_box("INBOX", 2, 1, 5);
                let cmd = p.line();
                let (tag, body) = cmd.split_once(' ').unwrap();
                assert_eq!(body, "UID SEARCH ALL");
                p.say(&format!(
                    "* ESEARCH (TAG \"{tag}\") UID ALL 12:11 COUNT 2\r\n{tag} OK done"
                ));
            }
            2 => {
                p.select_box("INBOX", 2, 1, 7);
                p.imap("UID SEARCH ALL", "* SEARCH 11 15");
                p.imap("UID FETCH 1:* (UID FLAGS RFC822.SIZE) (CHANGEDSINCE 5)",
                    "* 1 FETCH (UID 11 MODSEQ (6) FLAGS (\\Seen \\Flagged) RFC822.SIZE 400)\r\n* 2 FETCH (UID 15 FLAGS () RFC822.SIZE 100 MODSEQ (7))");
                p.body(15, &mail(3), "");
            }
            3 => {
                // A partial response is not proof that the missing message was removed.
                p.select_box("INBOX", 2, 1, 8);
                p.imap("UID SEARCH ALL", "* SEARCH 15");
                return;
            }
            4 => {
                // The same numeric UID is now a different message in a different epoch.
                p.select_box("INBOX", 1, 2, 8);
                p.imap(ALL, "* 1 FETCH (UID 11 FLAGS () RFC822.SIZE 101)");
                p.body(11, &mail(4), "");
            }
            _ => {
                p.select_box("INBOX", 0, 2, 9);
            }
        }
        p.bye();
    });
    let cfg = config(Receive::Imap, port, 465);
    let (db, _) = mailbox(&cfg);
    let c = client(&cfg);
    let n = sync::run(&db, &c, |_| true)?;
    assert!(n.full);
    assert_eq!((n.checked, n.added), (2, 1));
    let mut ix = Index::load(&db)?;
    let ids = ix.matching_ids(&db, "in:inbox is:unread 发票")?;
    assert_eq!(ids.len(), 1);
    db.modify(&ids, &Delta::new(&["local:keep"], &[]), false)?;
    assert_eq!(sync::run(&db, &c, |_| true)?.checked, 0);
    assert_eq!(sync::run(&db, &c, |_| true)?.added, 1);
    assert_eq!(ix.matching_ids(&db, "is:starred is:read")?, ids);
    assert!(db.message(ids[0])?.labels.contains(&"local:keep".into()));
    assert!(
        ix.matching_ids(&db, "rfc822msgid:m2@example.test")?
            .is_empty()
    );
    assert!(sync::run(&db, &c, |_| true).is_err());
    assert_eq!(ix.matching_ids(&db, "发票")?.len(), 2);
    sync::run(&db, &c, |_| true)?;
    assert_eq!(ix.matching_ids(&db, "发票")?.len(), 1);
    assert_eq!(
        ix.matching_ids(&db, "rfc822msgid:m4@example.test")?.len(),
        1
    );
    sync::run(&db, &c, |_| true)?;
    assert!(ix.matching_ids(&db, "发票")?.is_empty());
    h.join().unwrap();
    Ok(())
}

#[test]
fn offline_imap_star_and_move_reconcile_folder_membership_and_label_names() -> Result<()> {
    let (port, h) = fixture(3, |i, s| {
        let mut p = Peer::tls(s);
        p.login_imap(false);
        if i == 1 {
            for cmd in [
                "UID STORE 5 +FLAGS.SILENT (\\Seen)",
                "UID STORE 5 +FLAGS.SILENT (\\Flagged)",
                "UID MOVE 5 \"Archive\"",
            ] {
                if !cmd.contains("Flagged") {
                    p.imap(
                        "SELECT \"INBOX\" (CONDSTORE)",
                        "* 1 EXISTS\r\n* OK [UIDVALIDITY 15]",
                    );
                }
                p.imap(cmd, "");
            }
        } else {
            p.imap(LIST,&format!("{INBOX}\r\n* LIST (\\Archive) \"/\" \"Archive\"\r\n* LIST () \".\" \"Team.&i76LoQ-\"\r\n* LIST (\\NoSelect) \".\" \"Team\""));
            p.select_box("INBOX", usize::from(i == 0), 15, 4);
            if i == 0 {
                p.imap(ALL, "* 1 FETCH (UID 5 FLAGS () RFC822.SIZE 208)");
                p.body(5, &mail(1), "");
            }
            p.select_box("Archive", usize::from(i == 2), 18, 5);
            if i == 2 {
                p.imap(
                    ALL,
                    "* 1 FETCH (UID 17 FLAGS (\\Seen \\Flagged) RFC822.SIZE 208)",
                );
                p.body(17, &mail(1), "\\Seen \\Flagged");
            }
            p.select_box("Team.&i76LoQ-", 1, 40, 7);
            if i == 0 {
                p.imap(ALL, "* 1 FETCH (UID 31 FLAGS (\\Seen) RFC822.SIZE 223)");
                p.body(31, &mail(2), "\\Seen");
            } else {
                p.imap("UID SEARCH ALL", "* SEARCH 31");
            }
        }
        p.bye();
    });
    let cfg = config(Receive::Imap, port, 465);
    let (db, s) = mailbox(&cfg);
    sync::run(&db, &client(&cfg), |_| true)?;
    let mut ix = Index::load(&db)?;
    let inbox = ix.matching_ids(&db, "in:inbox")?;
    assert_eq!(ix.matching_ids(&db, "label:服务器/Team/设计")?.len(), 1);
    assert_eq!(inbox.len(), 1);
    db.modify(
        &inbox,
        &Delta::new(&["STARRED", "local:customer"], &["UNREAD"]),
        true,
    )?;
    db.modify(&inbox, &Delta::new(&[], &["INBOX"]), true)?;
    let mut delivery = Delivery::default();
    for _ in 0..2 {
        let applied = delivery.process(&db, &s, true, || Ok(client(&cfg)))?;
        assert_eq!(applied.as_deref(), Some("labels"));
    }
    drop(delivery);
    sync::run(&db, &client(&cfg), |_| true)?;
    assert!(ix.matching_ids(&db, "in:inbox")?.is_empty());
    assert_eq!(
        ix.matching_ids(&db, "is:starred is:read in:archive")?,
        inbox
    );
    assert!(
        db.message(inbox[0])?
            .labels
            .contains(&"local:customer".into())
    );
    assert_eq!(ix.matching_ids(&db, "发票")?.len(), 2);
    h.join().unwrap();
    Ok(())
}

#[test]
fn imap_interruption_keeps_finished_literals_and_must_refetch_only_missing_uid() -> Result<()> {
    let (port, h) = fixture(2, |i, s| {
        let mut p = Peer::tls(s);
        p.login_imap(false);
        p.imap(LIST, INBOX);
        p.select_box("INBOX", 2, 3, 10);
        p.imap(ALL,"* 1 FETCH (UID 2 FLAGS () RFC822.SIZE 300)\r\n* 2 FETCH (UID 3 FLAGS () RFC822.SIZE 300)");
        if i == 0 {
            assert!(p.line().contains("UID FETCH 3,2"));
            let msg = mail(3);
            p.say(&format!("* 2 FETCH (FLAGS () UID 3 BODY[] {{{}}}\r\n{msg})\r\n* 1 FETCH (UID 2 FLAGS () BODY[] {{500}}\r\npartial",msg.len()));
        } else {
            p.body(2, "not a mime message", "");
            p.bye();
        }
    });
    let cfg = config(Receive::Imap, port, 465);
    let (db, _) = mailbox(&cfg);
    assert!(sync::run(&db, &client(&cfg), |_| true).is_err());
    assert_eq!(db.ids("SELECT id FROM mail", [])?.len(), 1);
    assert!(db.ids("SELECT epoch FROM imap_boxes", [])?.is_empty());
    sync::run(&db, &client(&cfg), |_| true)?;
    assert_eq!(db.ids("SELECT id FROM mail", [])?.len(), 2);
    let id = Index::load(&db)?.matching_ids(&db, "filename:eml")?[0];
    assert_eq!(db.attachment(id, 0)?, b"not a mime message");
    h.join().unwrap();
    Ok(())
}

#[test]
fn imap_append_is_separate_from_smtp_and_checked_for_existing_copy() -> Result<()> {
    let (send, sent) = fixture(1, |_, s| {
        let mut p = Peer::tls(s);
        p.login_smtp(false, PASSWORD);
        super::transport::envelope(&mut p);
        super::transport::data(&mut p);
        p.say("250 accepted");
        p.expect("QUIT");
    });
    let (port, h) = fixture(2, |i, s| {
        let mut p = Peer::tls(s);
        p.login_imap(false);
        p.imap(LIST, "* LIST (\\Sent) \"/\" {4}\r\nSent");
        p.select_box("Sent", 1, 9, 10);
        let cmd = p.line();
        assert!(cmd.contains("UID SEARCH HEADER Message-ID \"<"));
        let tag = cmd.split_once(' ').unwrap().0;
        if i == 0 {
            p.say(&format!("* SEARCH\r\n{tag} OK search"));
            let cmd = p.line();
            assert!(cmd.contains("APPEND \"Sent\" (\\Seen)"));
            let tag = cmd.split_once(' ').unwrap().0;
            let n = cmd
                .split_once('{')
                .unwrap()
                .1
                .trim_end_matches('}')
                .parse()
                .unwrap();
            p.say("+ send");
            let literal = p.bytes(n);
            assert!(!String::from_utf8_lossy(&literal).contains("b@example.test"));
            p.expect("");
            p.say(&format!("{tag} OK uploaded"));
        } else {
            p.say(&format!("* SEARCH 1\r\n{tag} OK search"));
        }
        p.bye();
    });
    let mut cfg = config(Receive::Imap, port, send);
    cfg.append_sent = true;
    let (db, s) = mailbox(&cfg);
    outbox::schedule(&db, &template(), USER, now() - 1)?;
    assert_eq!(task(&db, &s, &cfg)?.as_deref(), Some("send"));
    sent.join().unwrap();
    let (uid, data): (String, String) =
        db.conn
            .query_row("SELECT uid,data FROM work WHERE kind='append'", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
    assert_eq!(task(&db, &s, &cfg)?.as_deref(), Some("append"));
    db.enqueue("append", &uid, now(), &data)?;
    assert_eq!(task(&db, &s, &cfg)?.as_deref(), Some("append"));
    assert!(outbox::list(&db)?.is_empty());
    h.join().unwrap();
    Ok(())
}

#[test]
fn copyuid_and_unreported_moves_never_replay_against_a_retired_uid() -> Result<()> {
    for copyuid in [true, false] {
        let (port, h) = fixture(if copyuid { 2 } else { 4 }, move |index, s| {
            let mut p = Peer::tls(s);
            p.login_imap(false);
            if index == 0 || index == 2 {
                p.imap(
                    LIST,
                    &format!("{INBOX}\r\n* LIST (\\Archive) \"/\" \"Archive\""),
                );
                p.select_box("INBOX", usize::from(index == 0), 1, 5);
                if index == 0 {
                    p.imap(ALL, "* 1 FETCH (FLAGS () UID 6 RFC822.SIZE 178)");
                    p.body(6, &mail(6), "");
                }
                p.select_box("Archive", usize::from(index == 2), 2, 7);
                if index == 2 {
                    p.imap(ALL, "* 1 FETCH (FLAGS () UID 81 RFC822.SIZE 201)");
                    p.body(81, &mail(6), "");
                }
            }
            if index == 1 {
                p.imap(
                    "SELECT \"INBOX\" (CONDSTORE)",
                    "* 1 EXISTS\r\n* OK [UIDVALIDITY 1]",
                );
                p.imap(
                    "UID MOVE 6 \"Archive\"",
                    if copyuid {
                        "* OK [COPYUID 2 6 81] moved"
                    } else {
                        ""
                    },
                );
            }
            if (index == 1 && copyuid) || index == 3 {
                p.imap(
                    "SELECT \"Archive\" (CONDSTORE)",
                    "* 1 EXISTS\r\n* OK [UIDVALIDITY 2]",
                );
                p.imap("UID STORE 81 +FLAGS.SILENT (\\Flagged)", "");
            }
            p.bye();
        });
        let cfg = config(Receive::Imap, port, 465);
        let (db, s) = mailbox(&cfg);
        sync::run(&db, &client(&cfg), |_| true)?;
        let ids = db.ids("SELECT id FROM mail", [])?;
        assert_eq!(ids.len(), 1);
        db.modify(&ids, &Delta::new(&[], &["INBOX"]), true)?;
        db.modify(&ids, &Delta::new(&["STARRED"], &[]), true)?;
        let mut d = Delivery::default();
        assert_eq!(
            d.process(&db, &s, true, || Ok(client(&cfg)))?.as_deref(),
            Some("labels")
        );
        assert!(d.needs_refresh);
        if !copyuid {
            assert!(
                d.process(&db, &s, true, || panic!("cannot submit using old UID"))?
                    .is_none()
            );
            drop(d);
            sync::run(&db, &client(&cfg), |_| true)?;
            d = Delivery::default();
        }
        assert_eq!(
            d.process(&db, &s, true, || Ok(client(&cfg)))?.as_deref(),
            Some("labels")
        );
        drop(d);
        assert!(db.ids("SELECT id FROM work", [])?.is_empty());
        assert_eq!(db.ids("SELECT rid FROM imap_items", [])?, [81]);
        assert_eq!(
            Index::load(&db)?.matching_ids(&db, "in:archive is:starred")?,
            ids
        );
        h.join().unwrap();
    }
    Ok(())
}
#[test]
fn restore_from_trash_missing_list_and_draft_flag_removal() -> Result<()> {
    let (port, h) = fixture(4, |index, s| {
        let mut p = Peer::tls(s);
        p.login_imap(false);
        if index == 1 {
            p.imap(LIST, "");
            return;
        }
        p.imap(LIST, &format!("{INBOX}\r\n* LIST (\\Trash) \"/\" \"Bin\""));
        p.select_box("INBOX", usize::from(index >= 2), 18, 0);
        if index >= 2 {
            let flag = if index == 2 { "\\Draft" } else { "" };
            p.imap(
                ALL,
                &format!("* 1 FETCH (FLAGS ({flag}) UID 11 RFC822.SIZE 130)"),
            );
            if index == 2 {
                p.body(11, &mail(1), flag);
            }
        }
        p.select_box("Bin", usize::from(index == 0), 32, 0);
        if index == 0 {
            p.imap(ALL, "* 1 FETCH (FLAGS (\\Seen) UID 7 RFC822.SIZE 130)");
            p.body(7, &mail(1), "\\Seen");
        }
        p.bye();
    });
    let cfg = config(Receive::Imap, port, 465);
    let (db, _) = mailbox(&cfg);
    let run = || sync::run(&db, &client(&cfg), |_| true);
    run()?;
    let id = db.ids("SELECT id FROM mail", [])?[0];
    assert!(db.message(id)?.has(bits::TRASH));
    assert!(run().is_err());
    assert!(db.message(id)?.has(bits::TRASH));
    run()?;
    let m = db.message(id)?;
    assert!(m.has(bits::INBOX) && m.has(bits::DRAFT) && !m.has(bits::TRASH));
    run()?;
    let m = db.message(id)?;
    assert!(m.has(bits::INBOX) && !m.has(bits::DRAFT));
    h.join().unwrap();
    Ok(())
}
#[test]
fn special_use_localized_folder_reprojects_existing_mail() -> Result<()> {
    let (port, h) = fixture(2, |index, s| {
        let mut p = Peer::tls(s);
        if index == 0 {
            p.login_imap(false);
        } else {
            p.say("* OK IMAP");
            p.imap("CAPABILITY", "* CAPABILITY IMAP4rev1");
            p.imap(&format!("LOGIN \"{USER}\" \"{PASSWORD}\""), "");
            p.imap("CAPABILITY", "* CAPABILITY IMAP4rev1 SPECIAL-USE CONDSTORE");
        }
        p.imap(LIST, &format!("{INBOX}\r\n* LIST () \"/\" \"Envoyes\""));
        if index == 1 {
            p.imap(
                "LIST (SPECIAL-USE) \"\" \"*\"",
                "* LIST (\\Sent) \"/\" \"Envoyes\"",
            );
        }
        p.select_box("INBOX", 0, 7, 0);
        p.select_box("Envoyes", 1, 8, 0);
        p.imap(ALL, "* 1 FETCH (FLAGS (\\Seen) UID 66 RFC822.SIZE 250)");
        if index == 0 {
            p.body(66, &mail(1), "\\Seen");
        }
        p.bye();
    });
    let cfg = config(Receive::Imap, port, 465);
    let (db, _) = mailbox(&cfg);
    sync::run(&db, &client(&cfg), |_| true)?;
    let ids = db.ids("SELECT id FROM mail", [])?;
    assert_eq!(db.labels()?.len(), 1);
    sync::run(&db, &client(&cfg), |_| true)?;
    assert_eq!(Index::load(&db)?.matching_ids(&db, "in:sent")?, ids);
    assert!(db.labels()?.is_empty());
    h.join().unwrap();
    Ok(())
}

#[test]
fn user_mailbox_move_is_scoped_to_the_active_server_and_keeps_local_tags() -> Result<()> {
    let (port, h) = fixture(2, |index, s| {
        let mut p = Peer::tls(s);
        p.login_imap(false);
        if index == 0 {
            p.imap(
                LIST,
                &format!("{INBOX}\r\n* LIST () \".\" \"Team.&i76LoQ-\""),
            );
            p.select_box("INBOX", 1, 1, 1);
            p.imap(ALL, "* 1 FETCH (FLAGS () UID 8 RFC822.SIZE 140)");
            p.body(8, &mail(1), "");
            p.select_box("Team.&i76LoQ-", 0, 2, 1);
        } else {
            p.imap(
                "SELECT \"INBOX\" (CONDSTORE)",
                "* 1 EXISTS\r\n* OK [UIDVALIDITY 1]",
            );
            p.imap(
                "UID MOVE 8 \"Team.&i76LoQ-\"",
                "* OK [COPYUID 2 8 99] moved",
            );
        }
        p.bye();
    });
    let cfg = config(Receive::Imap, port, 465);
    let (db, s) = mailbox(&cfg);
    sync::run(&db, &client(&cfg), |_| true)?;
    let ids = db.ids("SELECT id FROM mail", [])?;
    db.modify(&ids, &Delta::new(&["local:team"], &[]), true)?;
    assert!(db.ids("SELECT id FROM work", [])?.is_empty());
    let options = destinations(&db, &s)?;
    assert_eq!(options.len(), 1);
    assert!(options[0].1.starts_with("服务器/Team/"));
    assert!(move_to(&db, &ids, "local:team", "").is_err());
    let mut other = s.clone();
    other.mail.as_mut().unwrap().incoming.port = 40001;
    if other.mail == s.mail {
        other.mail.as_mut().unwrap().incoming.port = 40002;
    }
    assert!(destinations(&db, &other)?.is_empty());
    assert_eq!(move_to(&db, &ids, &options[0].0, "")?, 1);
    let mut delivery = Delivery::default();
    assert!(
        delivery
            .process(&db, &s, false, || panic!("pending snapshot"))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        delivery
            .process(&db, &s, true, || Ok(client(&cfg)))?
            .as_deref(),
        Some("labels")
    );
    drop(delivery);
    let m = db.message(ids[0])?;
    assert!(
        !m.has(bits::INBOX)
            && m.labels.contains(&options[0].0)
            && m.labels.contains(&"local:team".to_string())
    );
    let mut index = Index::load(&db)?;
    assert_eq!(
        index.matching_ids(&db, &format!("label:\"{}\"", options[0].0))?,
        ids
    );
    assert_eq!(
        index.matching_ids(&db, &format!("label:\"{}\"", options[0].1))?,
        ids
    );
    assert_eq!(db.ids("SELECT rid FROM imap_items", [])?, [99]);
    assert!(db.ids("SELECT id FROM work", [])?.is_empty());
    h.join().unwrap();
    Ok(())
}

#[test]
fn esearch_requires_stable_uids_consistent_counts_and_bounded_ranges() -> Result<()> {
    let parse = |raw: &str| imap::esearch(raw.split_ascii_whitespace(), "M7");
    assert_eq!(
        parse("(TAG \"M7\") UID ALL 2,8:6,12:13 COUNT 6")?
            .into_iter()
            .collect::<Vec<_>>(),
        [2, 6, 7, 8, 12, 13]
    );
    assert!(parse("UID COUNT 0")?.is_empty());
    assert!(parse("(TAG \"M7\") UID")?.is_empty());
    for bad in [
        "ALL 2:5",
        "(TAG \"M6\") UID ALL 8",
        "UID COUNT 1",
        "UID ALL 3,1:4",
        "UID MAX 4",
        "UID ALL 0",
        "UID ALL 1:*",
        "UID ALL 1:4294967295",
        "UID ALL 1:4 COUNT 3",
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn remote_junk_or_trash_does_not_reappear_when_local_snooze_expires() -> Result<()> {
    let (db, _) = mailbox(&config(Receive::Imap, 993, 465));
    for (i, folder) in ["TRASH", "SPAM"].into_iter().enumerate() {
        let mut m = crate::mime::parse(mail(i).as_bytes())?;
        m.uid = format!("imap:{i}");
        m.labels = vec!["INBOX".into()];
        let id = db.upsert(&m)?;
        let mut delta = Delta::new(&["SNOOZED"], &["INBOX"]);
        delta.snooze = Some(now() - 1);
        db.modify(&[id], &delta, true)?;
        sync::reflect(&db, id, Some(1), Some(folder), None)?;
        assert_eq!(db.wake_snoozed(true)?, 0);
        let m = db.message(id)?;
        assert!(m.labels.contains(&folder.to_string()));
        assert!(!m.has(bits::SNOOZED) && !m.has(bits::INBOX));
        assert_eq!(m.snooze, 0);
    }
    assert!(db.ids("SELECT id FROM work", [])?.is_empty());
    Ok(())
}
