use anyhow::Result;
use mailgull::{
    model::*,
    search::{Index, Sort},
    store::Store,
};
fn fixture() -> Result<(Store, Index)> {
    let db = Store::memory()?;
    let mut profile = Settings::with_account("main@example.test");
    profile.aliases.push("billing@example.test".into());
    db.save_settings(&profile)?;
    db.conn.execute(
        "INSERT INTO label_defs(uid,name) VALUES ('Label_1','公司/财务')",
        [],
    )?;
    let m=Message{uid:"m1".into(),thread:"thread1".into(),ts:1724560000,size:1573034,from:"Ann <billing@example.test>".into(),
        to:"work@vendor.test".into(),cc:"Jim <jim@acme.test>".into(),bcc:"ops@acme.test".into(),
        subject:"第一季度电子发票 invoice report".into(),text:"今晚和孩子吃饭。holiday a b vacation. hello world. https://docs.google.com/document/d/example".into(),
        rfc_id:"msg.101@example.test".into(),labels:vec!["INBOX".into(),"UNREAD".into(),"STARRED".into(),"Label_1".into(),"IMPORTANT".into()],
        headers:[("list-id".to_string(),"<list@acme.test>".to_string()),("x-custom".into(),"Smith:42".into()),("delivered-to".into(),"main@example.test".into())].into_iter().collect(),
        parts:vec![Part{name:"报表.pdf".into(),..Part::default()}],star:2,
        ..Message::default()};
    db.upsert(&m)?;
    db.upsert(&Message {
        uid: "m2".into(),
        thread: m.thread.clone(),
        ts: m.ts + 120,
        from: "Jim <jim@acme.test>".into(),
        to: "main@example.test".into(),
        subject: "回复".into(),
        text: "支付成功 vacation then holiday.".into(),
        labels: vec!["INBOX".into()],
        ..Message::default()
    })?;
    db.upsert(&Message {
        uid: "m3".into(),
        thread: "thread2".into(),
        ts: now(),
        from: "bob@example.test".into(),
        subject: "转发赠票".into(),
        text: "youtube.com/video".into(),
        labels: vec!["CATEGORY_PROMOTIONS".into(), "MUTED".into()],
        ..Message::default()
    })?;
    db.upsert(&Message {
        uid: "m4".into(),
        thread: "thread3".into(),
        ts: now(),
        subject: "重复发票".into(),
        labels: vec!["SPAM".into()],
        ..Message::default()
    })?;
    db.upsert(&Message {
        uid: "m5".into(),
        thread: "thread4".into(),
        ts: now(),
        subject: "重复发票".into(),
        labels: vec!["TRASH".into()],
        ..Message::default()
    })?;
    let index = Index::load(&db)?;
    Ok((db, index))
}
#[test]
fn gmail_syntax() -> Result<()> {
    let (db, mut ix) = fixture()?;
    assert_eq!(ix.matching_ids(&db, "holiday AROUND 2 vacation")?, [1, 2]);
    assert_eq!(ix.matching_ids(&db, "\"holiday AROUND 2 vacation\"")?, [1]);
    let cases = &[
        ("发票", 1),
        ("票", 2),
        ("from:me", 1),
        ("from:main@example.test", 1),
        ("cc:jim", 1),
        ("bcc:ops", 1),
        ("to:me", 1),
        ("from:ann AND to:work", 1),
        ("deliveredto:me", 1),
        ("subject:(发票 invoice)", 1),
        ("label:公司/财务", 1),
        ("is:read", 2),
        ("is:important", 1),
        ("is:unread", 1),
        ("is:starred", 1),
        ("is:muted", 1),
        ("has:attachment", 1),
        ("has:userlabels", 1),
        ("has:nouserlabels", 2),
        ("has:drive has:document", 1),
        ("has:red-star", 1),
        ("has:yellow-star", 0),
        ("list:list@acme.test", 1),
        ("filename:pdf", 1),
        ("\"hello world\"", 1),
        ("\"world hello\"", 0),
        ("+invoice", 1),
        ("+invo", 0),
        ("holiday AROUND 2 vacation", 1),
        ("\"holiday AROUND 2 vacation\"", 1),
        ("holiday AROUND 0 vacation", 0),
        ("category:promotions", 1),
        ("in:archive", 1),
        ("in:anywhere 发票", 3),
        ("in:trash 发票", 1),
        ("in:spam", 1),
        ("in:inbox -is:starred", 1),
        ("after:2024/01/01 before:2025/1/1", 1),
        ("newer:2024/01/01 older:2025/01/01", 1),
        ("newer_than:7d", 1),
        ("older_than:30d", 1),
        ("rfc822msgid:msg.101@example.test", 1),
        ("header:X-Custom:smith:42", 1),
        ("header:x-custom", 1),
        ("{from:me from:bob}", 2),
        ("(from:me OR from:bob) -has:youtube", 1),
        ("size:1M", 1),
        ("larger:1.5M", 1),
        ("smaller:1k", 2),
        ("subject:invoice body:支付", 1),
        ("subject:invoice -is:important", 1),
    ];
    for &(q, expected) in cases {
        let p = ix.page(&db, q, Sort::Recent, 0, 50)?;
        assert_eq!(p.total, expected, "{q}");
    }
    Ok(())
}
#[test]
fn index_refresh_cancel_and_page() -> Result<()> {
    use std::sync::{Arc, atomic::AtomicU64};
    let (mut db, mut ix) = fixture()?;
    let first = ix.page(&db, "", Sort::Recent, 0, 1)?;
    let second = ix.page(&db, "", Sort::Recent, 1, 1)?;
    assert_eq!(first.total, 2);
    assert_ne!(first.rows[0].tid, second.rows[0].tid);
    assert_eq!(second.rows[0].count, 2);
    db.modify(&[1], &Delta::new(&["TRASH"], &["INBOX"]), false)?;
    assert_eq!(ix.page(&db, "发票", Sort::Recent, 0, 50)?.total, 0);
    db.remove("m1")?;
    assert_eq!(
        ix.page(&db, "in:anywhere 发票", Sort::Recent, 0, 50)?.total,
        2
    );
    let serial = Arc::new(AtomicU64::new(2));
    ix.cancel_when_changed(&mut db, serial.clone(), 1)?;
    assert!(ix.page(&db, "", Sort::Recent, 0, 50).is_err());
    // A superseded request must not interrupt the next refresh or an unrelated query.
    assert_eq!(
        db.ids("WITH RECURSIVE seq(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM seq WHERE i<5000) SELECT max(i) FROM seq", [])?,
        [5000]
    );
    ix.cancel_when_changed(&mut db, serial, 2)?;
    assert_eq!(
        ix.page(&db, "in:anywhere 发票", Sort::Recent, 0, 50)?.total,
        2
    );
    Ok(())
}
#[test]
fn operators_reject_malformed_input() -> Result<()> {
    let (db, mut ix) = fixture()?;
    for q in [
        "header:",
        "after:bad",
        "(((((",
        "foo OR",
        "home AROUND -1 money",
        "size:invalid",
        "{",
        "\"unterminated",
    ] {
        assert!(ix.page(&db, q, Sort::Recent, 0, 50).is_err(), "{q}");
    }
    for q in [
        "hello' OR '1=1",
        "*",
        "subject:;",
        "-is:read",
        "subject:世界",
        "in:anywhere",
        "\"foo:bar\"",
    ] {
        let _ = ix.page(&db, q, Sort::Relevant, 0, 50);
    }
    assert_eq!(ix.mail_count(), 5);
    Ok(())
}

#[test]
fn numbers_literals_and_indexed_distance() -> Result<()> {
    let db = Store::memory()?;
    for (i, value) in [
        "编码 01.2047-100 订单 已 确认",
        "编号 01-2047-100 确认 这笔 订单",
        "from:someone 等待确认",
    ]
    .iter()
    .enumerate()
    {
        db.upsert(&Message {
            uid: i.to_string(),
            thread: format!("t{i}"),
            text: value.to_string(),
            attachment_text: if i == 0 {
                "visit this venue".into()
            } else {
                String::new()
            },
            ..Default::default()
        })?;
    }
    let mut ix = Index::load(&db)?;
    for (q, ids) in [
        ("01.2047", vec![1]),
        ("2047", vec![2]),
        ("100", vec![1, 2]),
        ("\"from:someone\"", vec![3]),
        ("from:someone", vec![]),
        ("\"订单 AROUND 1 确认\"", vec![1]),
        ("\"确认 AROUND 2 订单\"", vec![2]),
        ("订单 AROUND 2 确认", vec![1, 2]),
        ("\"visit AROUND 1 venue\"", vec![1]),
        ("\"visit AROUND 0 venue\"", vec![]),
    ] {
        assert_eq!(ix.matching_ids(&db, q)?, ids, "{q}");
    }
    Ok(())
}
#[test]
fn thread_flags_ignore_hidden_siblings() -> Result<()> {
    let (db, mut ix) = fixture()?;
    db.upsert(&Message {
        uid: "trashed".into(),
        thread: "thread1".into(),
        ts: now(),
        labels: vec!["TRASH".into()],
        ..Default::default()
    })?;
    let r = ix
        .page(&db, "in:inbox", Sort::Recent, 0, 50)?
        .rows
        .remove(0);
    assert_eq!(r.id, 2);
    assert_eq!(r.star_id, 1);
    assert!(r.has(bits::UNREAD) && r.has(bits::STAR));
    assert_eq!(r.count, 2);
    assert_eq!(
        ix.page(&db, "in:anywhere body:支付", Sort::Recent, 0, 50)?
            .rows[0]
            .count,
        3
    );
    Ok(())
}

#[test]
fn precise_address_lists_headers_and_cross_message_groups() -> Result<()> {
    let (db, mut ix) = fixture()?;
    db.upsert(&Message {
        uid: "special".into(),
        thread: "else".into(),
        from: "Ann <other.billing@example.test.remote>".into(),
        to: "main@example.test.not-mine".into(),
        headers: [
            ("list-id".into(), "News <updates.example.test>".into()),
            ("list-post".into(), "<mailto:letters@news.test>".into()),
            (
                "x-google-calendar-notification".into(),
                "rsvpWithNote".into(),
            ),
            ("content-type".into(), "Application/PKCS7-MIME".into()),
        ]
        .into(),
        ..Default::default()
    })?;
    for (q, ids) in [
        ("from:billing@example.test", vec![1]),
        ("from:me", vec![1]),
        ("to:me", vec![2]),
        ("deliveredto:me", vec![1]),
        ("list:updates@example.test", vec![6]),
        ("list:letters@news.test", vec![6]),
        ("label:encryptedmail", vec![6]),
        (
            "header:X-Google-Calendar-Notification:rsvpWithNote",
            vec![6],
        ),
        ("header:X-Custom:\"Smith:42\"", vec![1]),
        ("after:04/16/2024 before:01/01/2025", vec![1, 2]),
    ] {
        assert_eq!(ix.matching_ids(&db, q)?, ids, "{q}");
    }
    assert_eq!(
        ix.page(
            &db,
            "(subject:invoice OR from:absent) is:read",
            Sort::Recent,
            0,
            50
        )?
        .total,
        1
    );
    assert_eq!(
        ix.page(
            &db,
            "body:(holiday AROUND 2 vacation) cc:jim",
            Sort::Recent,
            0,
            50
        )?
        .total,
        1
    );
    let mut first = db.message(1)?;
    first.from = "Other <another@example.test>".into();
    db.upsert(&first)?;
    assert!(ix.matching_ids(&db, "from:me")?.is_empty());
    db.rebuild_index()?;
    assert_eq!(ix.matching_ids(&db, "list:updates@example.test")?, [6]);
    Ok(())
}
#[test]
fn all_star_variants_folders_and_attachment_kinds() -> Result<()> {
    let db = Store::memory()?;
    for (i, _) in STARS.iter().enumerate() {
        db.upsert(&Message {
            uid: format!("m{i}"),
            thread: format!("t{i}"),
            labels: vec![
                "STARRED".into(),
                [
                    "CATEGORY_PERSONAL",
                    "CATEGORY_SOCIAL",
                    "CATEGORY_UPDATES",
                    "CATEGORY_FORUMS",
                    "CATEGORY_PROMOTIONS",
                    "CATEGORY_PURCHASES",
                    "CATEGORY_RESERVATIONS",
                    "SENT",
                    "DRAFT",
                    "MUTED",
                    "IMPORTANT",
                    "SNOOZED",
                ][i]
                    .into(),
            ],
            star: i as u8,
            text: if i == 1 {
                "https://docs.google.com/spreadsheets/d/a https://docs.google.com/presentation/d/b"
                    .into()
            } else {
                String::new()
            },
            ..Default::default()
        })?;
    }
    let mut ix = Index::load(&db)?;
    for (i, star) in STARS.iter().enumerate() {
        assert_eq!(
            ix.matching_ids(&db, &format!("has:{star}"))?,
            [i as i64 + 1]
        );
    }
    for (name, id) in [
        ("category:social", 2),
        ("category:updates", 3),
        ("category:forums", 4),
        ("category:promotions", 5),
        ("category:purchases", 6),
        ("category:reservations", 7),
        ("in:sent", 8),
        ("in:draft", 9),
        ("is:muted", 10),
        ("is:important", 11),
        ("in:snoozed", 12),
        ("has:drive has:spreadsheet has:presentation", 2),
    ] {
        assert_eq!(ix.matching_ids(&db, name)?, [id], "{name}");
    }
    Ok(())
}
#[test]
fn relevance_respects_subject_and_frequent_participants() -> Result<()> {
    let db = Store::memory()?;
    for (i, (sender, title)) in [
        ("old@a.test", "发票"),
        ("a@b.test", "报表"),
        ("b@c.test", "报表"),
        ("a@b.test", "上次的资料"),
    ]
    .iter()
    .enumerate()
    {
        db.upsert(&Message {
            uid: i.to_string(),
            thread: i.to_string(),
            ts: i as i64 * 300,
            from: sender.to_string(),
            subject: title.to_string(),
            text: if i < 3 {
                "请查收发票".into()
            } else {
                "无关".into()
            },
            ..Default::default()
        })?;
    }
    let mut ix = Index::load(&db)?;
    assert_eq!(ix.page(&db, "发票", Sort::Recent, 0, 3)?.rows[0].id, 3);
    assert_eq!(ix.page(&db, "发票", Sort::Relevant, 0, 3)?.rows[0].id, 1);
    db.opened(4)?;
    let res = ix.page(&db, "发票", Sort::Relevant, 0, 3)?;
    assert_eq!(res.rows.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2, 3]);
    Ok(())
}

#[test]
fn searchable_private_draft_and_atomic_outbox_transition() -> Result<()> {
    let db = Store::memory()?;
    let mut settings = Settings::with_account("local");
    settings.aliases = vec!["me@example.test".into()];
    db.save_settings(&settings)?;
    let mut d = Draft {
        to: "a@example.test".into(),
        subject: "发送前".into(),
        body: "明天复核".into(),
        files: vec!["尚未读取的资料.pdf".into()],
        ..Draft::blank()
    };
    db.save_draft(&d)?;
    let mut ix = Index::load(&db)?;
    assert_eq!(
        ix.matching_ids(&db, "in:draft from:me filename:pdf 复核")?
            .len(),
        1
    );
    d.body = "已经校对".into();
    d.files.clear();
    db.save_draft(&d)?;
    assert!(ix.matching_ids(&db, "复核")?.is_empty());
    assert_eq!(ix.matching_ids(&db, "校对")?.len(), 1);
    let job = mailgull::outbox::schedule(&db, &d, "me@example.test", now() + 600)?;
    assert!(ix.matching_ids(&db, "in:draft")?.is_empty());
    mailgull::outbox::cancel(&db, job)?;
    assert_eq!(ix.matching_ids(&db, "校对")?.len(), 1);
    db.discard_draft(&d.id)?;
    assert!(ix.matching_ids(&db, "in:draft")?.is_empty());
    db.integrity()?;
    Ok(())
}

#[test]
fn exact_mailbox_masks_track_role_updates_deletion_and_rebuilds() -> Result<()> {
    let (db, mut idx) = fixture()?;
    let before = idx.matching_ids(&db, "to:work@vendor.test")?;
    assert_eq!(before.len(), 1);
    assert!(idx.matching_ids(&db, "cc:work@vendor.test")?.is_empty());
    assert_eq!(idx.matching_ids(&db, "to:WORK@vendor.test")?, before);
    let mut letter = db.message(before[0])?;
    letter.cc = letter.to;
    letter.to = "elsewhere@example.test".into();
    db.upsert(&letter)?;
    assert!(idx.matching_ids(&db, "to:work@vendor.test")?.is_empty());
    assert_eq!(idx.matching_ids(&db, "cc:work@vendor.test")?, before);
    db.rebuild_index()?;
    assert_eq!(idx.matching_ids(&db, "cc:work@vendor.test")?, before);
    db.remove(&letter.uid)?;
    assert!(idx.matching_ids(&db, "cc:work@vendor.test")?.is_empty());
    Ok(())
}

#[test]
fn advanced_search_round_trips_terms_and_preserves_unrepresented_logic() -> Result<()> {
    use mailgull::query::{forms::Form, parse};
    let (db, mut ix) = fixture()?;
    let raw = r#"from:me to:work subject:"invoice report" 电子发票 -movie filename:pdf after:2024/01/01 before:2025/02/01 smaller:2M has:attachment in:anywhere"#;
    let form = Form::read(raw);
    assert!(form.attachment && form.smaller && form.anywhere);
    assert_eq!(form.fields["title"], "invoice report");
    assert_eq!(form.fields["contains"], "电子发票");
    assert_eq!(form.fields["recipient"], "work");
    assert_eq!(form.fields["exclude"], "movie");
    for source in [
        raw,
        r#"from:me AND subject:(发票 invoice) -is:muted"#,
        r#"{from:me from:bob} "hello world" after:2024/01/01"#,
        r#""from:me" "A  OR  B" -from:foo"#,
        r#"from:ann from:bob -invoice -dinner"#,
        r#"subject:"发票" "holiday AROUND 2 vacation" header:X-Custom:42"#,
        r#"is:read OR from:me"#,
        r#"to:(me OR work) "holiday" AROUND 3 vacation"#,
        r#"from:me "hello  world" -"not this" +report"#,
        r#"in:anywhere 发票 -label:"公司/财务""#,
        r#"subject:"hello (there) \"hi\" \\ test""#,
        "from:me AND to:work AND cc:jim",
        "(from:ann OR from:bob) has:attachment",
        r#"subject:"或" -("hello world" OR 转发)"#,
    ] {
        let query = Form::read(source).query();
        parse(&query)?;
        assert_eq!(
            ix.matching_ids(&db, source)?,
            ix.matching_ids(&db, &query)?,
            "{source} => {query}"
        );
    }
    let mut f = Form::read("from:me OR from:bob");
    f.attachment = true;
    assert_eq!(f.query(), "(from:me OR from:bob) has:attachment");
    assert_eq!(ix.matching_ids(&db, &f.query())?, [1]);
    Ok(())
}

#[test]
fn removable_search_chips_preserve_nested_expressions() {
    use mailgull::query::forms::display_clauses;
    assert_eq!(
        display_clauses(r#"from:me AND subject:(报价 OR 报销) "hello  world" -in:trash"#),
        [
            "from:me",
            "subject:(报价 OR 报销)",
            r#""hello  world""#,
            "-in:trash"
        ]
    );
    for expr in ["from:amy OR from:bob", "{to:me is:unread}", "subject:("] {
        assert_eq!(display_clauses(expr), [expr]);
    }
}

#[test]
fn toggling_chips_ignores_quoted_negated_and_alternative_terms() -> Result<()> {
    use mailgull::query::forms::{active_filters, toggle};
    let filter = "is:unread";
    for raw in [
        r#""abc is:unread xyz""#,
        "subject:(is:unread design)",
        "-is:unread has:attachment",
        "{to:me is:unread}",
        "from:amy OR from:bob is:unread",
        "from:me (is:unread OR is:important)",
        r#""is:unread""#,
        r#"subject:"a  is:unread b""#,
    ] {
        assert!(!active_filters(raw).iter().any(|s| s == filter), "{raw}");
        let with = toggle(raw, filter)?;
        assert!(active_filters(&with).iter().any(|s| s == filter), "{with}");
        let restored = toggle(&with, filter)?;
        assert!(
            restored == raw || restored == format!("({raw})"),
            "{restored}"
        );
    }
    assert_eq!(
        toggle("from:amy OR from:bob", filter)?,
        "(from:amy OR from:bob) is:unread"
    );
    assert_eq!(
        toggle("IS:UNREAD AND subject:design", filter)?,
        "subject:design"
    );
    assert_eq!(
        toggle(r#""hello  world" is:unread"#, filter)?,
        r#""hello  world""#
    );
    assert_eq!(toggle("is:unread", filter)?, "");
    assert!(toggle("from:amy OR", filter).is_err());
    Ok(())
}

#[test]
fn concurrent_sync_is_atomic_and_cached_hits_expire_after_wal_commit() -> Result<()> {
    use std::fs;
    use std::sync::mpsc::channel;
    let home = std::env::temp_dir().join(unique());
    let path = home.join("mail.sqlite");
    let db = Store::open(&path)?;
    let message = Message {
        uid: "source".into(),
        thread: "one".into(),
        subject: "原始主题".into(),
        text: "第一版".into(),
        from: "old@example.test".into(),
        ..Message::default()
    };
    db.upsert(&message)?;
    let mut ix = Index::load(&db)?;
    let old = "from:old@example.test subject:原始主题 第一版";
    let new = "from:new@example.test subject:更新主题 第二版";
    assert_eq!(ix.matching_ids(&db, old)?, [1]);
    assert!(ix.matching_ids(&db, new)?.is_empty());
    let (changed_tx, changed_rx) = channel();
    let (ack_tx, ack_rx) = channel();
    let writer = std::thread::spawn(move || -> Result<()> {
        let db = Store::open(&path)?;
        db.transaction(|db| {
            db.upsert(&Message {
                subject: "更新主题".into(),
                text: "第二版".into(),
                from: "new@example.test".into(),
                ..message
            })?;
            changed_tx.send(())?;
            ack_rx.recv_timeout(std::time::Duration::from_secs(5))?;
            Ok(())
        })
    });
    changed_rx.recv_timeout(std::time::Duration::from_secs(5))?;
    assert_eq!(
        ix.page(&db, old, Sort::Relevant, 0, 50)?.rows[0].subject,
        "原始主题"
    );
    assert!(ix.page(&db, new, Sort::Recent, 0, 50)?.rows.is_empty());
    ack_tx.send(())?;
    writer.join().unwrap()?;
    assert_eq!(ix.matching_ids(&db, new)?, [1]);
    assert!(ix.matching_ids(&db, old)?.is_empty());
    // Simulate a reader idle for longer than the retained change log.
    db.modify(&[1], &Delta::new(&["STARRED"], &[]), false)?;
    db.conn.execute_batch(
        "WITH RECURSIVE versions(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM versions WHERE n<5500)
        INSERT INTO changed(mail) SELECT 1 FROM versions",
    )?;
    assert_eq!(ix.matching_ids(&db, "is:starred 第二版")?, [1]);
    db.rebuild_index()?;
    assert_eq!(ix.matching_ids(&db, new)?, [1]);
    db.remove("source")?;
    assert!(ix.page(&db, new, Sort::Relevant, 0, 50)?.rows.is_empty());
    assert_eq!(ix.mail_count(), 0);
    drop(db);
    fs::remove_dir_all(home)?;
    Ok(())
}

#[test]
fn frequent_postings_match_fts_after_append_replace_delete_and_rebuild() -> Result<()> {
    let mut db = Store::memory()?;
    let letter = |i: usize, body: &str| Message {
        uid: format!("unique-{i}"),
        thread: format!("thread-{i}"),
        ts: i as i64,
        labels: vec!["INBOX".to_owned()],
        subject: "公司的通知".into(),
        text: body.to_owned(),
        ..Message::default()
    };
    db.transaction(|db| {
        for i in 1..=4096 {
            let body = if i % 3 == 0 {
                "邮件变更 Ticket Update"
            } else {
                "订单确认 Ticket Confirmation"
            };
            db.upsert(&letter(i, body))?;
        }
        Ok(())
    })?;
    db.optimize_search()?;
    assert_eq!(db.get("frequent_through")?.as_deref(), Some("4096"));
    assert!(db.ids("SELECT count(*) FROM frequent_terms", [])?[0] > 5);
    let mut index = Index::load(&db)?;
    let check = |idx: &mut Index| -> Result<()> {
        for (q, fts) in [
            ("订单", "\"订 单\""),
            ("\"TICKET confirmation\"", "\"ticket confirmation\""),
            ("ticket", "\"ticket\""),
            ("变更", "\"变 更\""),
            ("订单确认", "\"订 单 确 认\""),
            ("公司的通知", "\"公 司 的 通 知\""),
            ("subject:公司的通知", "subject:\"公 司 的 通 知\""),
        ] {
            let sql = "SELECT rowid FROM search WHERE search MATCH ? ORDER BY rowid";
            assert_eq!(idx.matching_ids(&db, q)?, db.ids(sql, [fts])?, "{q}");
        }
        Ok(())
    };
    check(&mut index)?;
    db.upsert(&letter(4097, "订单确认 ticket confirmation"))?;
    let mut different = letter(4098, "这里只在正文提及公司的通知");
    different.subject = "另一主题".into();
    db.upsert(&different)?;
    check(&mut index)?;
    db.remove("unique-65")?;
    check(&mut index)?;
    assert!(
        db.transaction(|db| -> Result<()> {
            db.upsert(&letter(1, "其他内容"))?;
            anyhow::bail!("rollback")
        })
        .is_err()
    );
    assert_eq!(db.get("frequent_through")?.as_deref(), Some("4096"));
    db.upsert(&letter(4031, "邮件变更 ticket update"))?;
    db.upsert(&letter(4032, "订单确认 ticket confirmation"))?;
    assert_eq!(db.get("frequent_through")?.as_deref(), Some("4030"));
    db.modify(&[2], &Delta::new(&["SPAM"], &["INBOX"]), false)?;
    assert!(!index.matching_ids(&db, "订单")?.contains(&2));
    assert!(index.matching_ids(&db, "in:anywhere 订单")?.contains(&2));
    db.modify(&[2], &Delta::new(&["INBOX"], &["SPAM"]), false)?;
    check(&mut index)?;
    db.integrity()?;
    db.conn
        .execute("UPDATE frequent_terms SET hits=zeroblob(length(hits))", [])?;
    assert!(db.integrity().is_err());
    check(&mut Index::load(&db)?)?;
    db.rebuild_index()?;
    assert!(db.get("frequent_through")?.is_none());
    check(&mut index)?;
    db.integrity()?;
    Ok(())
}

#[test]
fn date_units_near_ranking_and_invalid_operator_boundaries() -> Result<()> {
    use chrono::{Local, TimeZone};
    use mailgull::query;
    let at = |y, m, d| Local.with_ymd_and_hms(y, m, d, 12, 0, 0).single().unwrap();
    let base = at(2024, 3, 31);
    assert_eq!(query::date("1m", true, base)?, at(2024, 2, 29).timestamp());
    assert_eq!(
        query::date("1y", true, at(2024, 2, 29))?,
        at(2023, 2, 28).timestamp()
    );
    assert_eq!(query::date("1700000000", false, base)?, 1700000000);
    for input in ["", "1w", "100001y"] {
        assert!(query::date(input, true, base).is_err());
    }
    assert_eq!(query::size("1.5G")?, 1610612736);
    for invalid in [
        r#""foo AROUND 3""#,
        "a AROUND 10001 b",
        "is:x AROUND 3 y",
        "{-}",
        "( OR )",
    ] {
        assert!(query::parse(invalid).is_err(), "{invalid}");
    }
    assert_eq!(
        query::parse("opaque:literal")?,
        query::Expr::Term(String::new(), "opaque:literal".into())
    );
    let (db, mut index) = fixture()?;
    assert_eq!(
        index
            .page(
                &db,
                "subject:invoice AROUND 2 report",
                Sort::Relevant,
                0,
                50
            )?
            .total,
        1
    );
    assert_eq!(index.matching_ids(&db, "{from:Jim OR from:Ann}")?, [1, 2]);
    assert_eq!(mailgull::search::tokens("a\0b\u{e000}c"), "a b c");
    Ok(())
}

#[test]
fn folder_synonyms_header_fragments_and_evicted_address_masks() -> Result<()> {
    let (db, mut index) = fixture()?;
    for (term, expected) in [
        ("in:all", vec![1, 2, 3]),
        ("is:unimportant", vec![2, 3]),
        ("is:unstarred", vec![2, 3]),
        ("in:bin", vec![5]),
        ("has:images", vec![]),
        ("has:calendar", vec![]),
        ("has:subscription", vec![]),
        ("list:acme", vec![1]),
        ("deliveredto:main", vec![1]),
    ] {
        assert_eq!(index.matching_ids(&db, term)?, expected, "{term}");
    }
    assert!(index.matching_ids(&db, "category:unknown").is_err());
    let original = index.matching_ids(&db, "from:jim@acme.test")?;
    for n in 0..70 {
        assert!(
            index
                .matching_ids(&db, &format!("from:unknown{n}@example.test"))?
                .is_empty()
        );
    }
    assert_eq!(index.matching_ids(&db, "from:jim@acme.test")?, original);
    Ok(())
}
