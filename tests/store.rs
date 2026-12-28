use anyhow::Result;
use mailgull::{model::*, store::Store};
fn mail(uid: &str) -> Message {
    Message {
        uid: uid.into(),
        thread: "s1".into(),
        from: "小红 <hong@example.test>".into(),
        subject: "资料".into(),
        text: "测试的附件".into(),
        labels: vec!["INBOX".into(), "UNREAD".into()],
        parts: vec![Part {
            name: "测试.txt".into(),
            mime: "text/plain".into(),
            size: 2,
            data: vec![1, 2],
            ..Default::default()
        }],
        ..Default::default()
    }
}
#[test]
fn replay_preserves_pending_and_local_state() -> Result<()> {
    let db = Store::memory()?;
    let m = mail("a");
    let id = db.upsert(&m)?;
    let mut delta = Delta::new(&["STARRED", "SNOOZED"], &["UNREAD", "INBOX"]);
    delta.star = Some(3);
    delta.snooze = Some(now() - 5);
    db.modify(&[id], &delta, true)?;
    assert_eq!(db.upsert(&m)?, id);
    let updated = db.message(id)?;
    assert!(updated.has(bits::STAR));
    assert!(!updated.has(bits::UNREAD));
    assert_eq!(updated.snooze, delta.snooze.unwrap());
    assert_eq!(updated.star, 3);
    assert_eq!(db.attachment(id, 0)?, vec![1, 2]);
    assert_eq!(db.wake_snoozed(true)?, 1);
    assert!(db.message(id)?.has(bits::INBOX));
    assert_eq!(db.wake_snoozed(true)?, 0);
    assert_eq!(db.thread(1)?.len(), 1);
    db.integrity()?;
    db.remove("a")?;
    db.integrity()?;
    assert!(db.attachment(id, 0).is_err());
    Ok(())
}
#[test]
fn batch_atomic_and_index_rebuild() -> Result<()> {
    let db = Store::memory()?;
    let id = db.upsert(&mail("id1"))?;
    assert!(
        db.modify(&[id, 99999], &Delta::new(&["TRASH"], &["INBOX"]), true)
            .is_err()
    );
    assert!(db.message(id)?.has(bits::INBOX));
    assert!(db.ids("SELECT id FROM work", [])?.is_empty());
    db.conn.execute("DELETE FROM search", [])?;
    assert!(db.integrity().is_err());
    db.rebuild_index()?;
    db.integrity()?;
    assert_eq!(
        db.ids(
            "SELECT rowid FROM search WHERE search MATCH ?",
            ["\"测 试\""]
        )?,
        [id]
    );
    Ok(())
}
#[test]
fn stores_and_drafts_are_private_and_durable() -> Result<()> {
    let tmp = std::env::temp_dir().join(unique());
    let path = tmp.join("a/mail.sqlite");
    let draft = Draft {
        body: "文档".into(),
        ..Draft::blank()
    };
    {
        let db = Store::open(&path)?;
        db.save_draft(&draft)?;
        db.upsert(&mail("m"))?;
        db.remember_query("资料")?;
    }
    let other = Store::open(&tmp.join("b/mail.sqlite"))?;
    assert!(other.drafts()?.is_empty());
    assert!(other.thread(1)?.is_empty());
    assert!(other.suggestions("", false)?.is_empty());
    let db = Store::open(&path)?;
    assert_eq!(db.drafts()?[0].body, "文档");
    assert_eq!(db.thread(1)?.len(), 1);
    assert_eq!(db.suggestions("hong", true)?, ["hong@example.test"]);
    db.discard_draft(&draft.id)?;
    assert!(db.drafts()?.is_empty());
    drop(other);
    drop(db);
    std::fs::remove_dir_all(tmp)?;
    Ok(())
}

#[test]
fn repeated_takeout_import_applies_rules_only_on_insert() -> Result<()> {
    let db = Store::memory()?;
    let mut s = Settings::with_account("local");
    for (q, action) in [
        ("subject:发票", Delta::new(&[], &["INBOX"])),
        ("in:inbox from:store", Delta::new(&["STARRED"], &["UNREAD"])),
    ] {
        s.filters.push(Rule {
            id: unique(),
            query: q.to_string(),
            changes: action,
            ..Rule::default()
        });
    }
    db.save_settings(&s)?;
    let path = std::env::temp_dir().join(format!("{}.eml", unique()));
    std::fs::write(
        &path,
        "From: store@example.test\r\nSubject: 最新发票\r\nX-Gmail-Labels: Inbox,Unread,公司/报销\r\n\r\nThanks\r\n",
    )?;
    let paths = std::slice::from_ref(&path);
    assert_eq!(mailgull::mime::import(&db, paths)?, 1);
    let m = db.message(1)?;
    assert!(m.has(bits::STAR));
    assert!(!m.has(bits::INBOX | bits::UNREAD));
    assert_eq!(db.labels()?[0].1, "公司/报销");
    db.modify(&[1], &Delta::new(&["UNREAD"], &["STARRED"]), false)?;
    assert_eq!(mailgull::mime::import(&db, paths)?, 0);
    assert!(db.message(1)?.has(bits::UNREAD));
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn muted_new_mail_and_category_removal() -> Result<()> {
    let db = Store::memory()?;
    db.upsert(&mail("old"))?;
    db.modify(&[1], &Delta::new(&["MUTED"], &["INBOX"]), false)?;
    let mut next = mail("new");
    next.labels.push("CATEGORY_PURCHASES".into());
    db.upsert(&next)?;
    assert!(!db.message(2)?.has(bits::INBOX));
    assert!(db.message(2)?.has(bits::MUTED));
    db.modify(&[2], &Delta::new(&[], &["CATEGORY_PURCHASES"]), false)?;
    assert!(!db.summary(2, 1)?.has(bits::PURCHASES));
    Ok(())
}

#[test]
fn attachment_export_never_follows_existing_link() -> Result<()> {
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };
    let dir = std::env::temp_dir().join(unique());
    fs::create_dir(&dir)?;
    let other = dir.join("other");
    let dest = dir.join("附件.pdf");
    fs::write(&other, b"original")?;
    symlink(&other, &dest)?;
    mailgull::native::write_attachment(&dest, b"message")?;
    assert_eq!(fs::read(&other)?, b"original");
    assert_eq!(fs::read(&dest)?, b"message");
    assert_eq!(fs::metadata(&dest)?.permissions().mode() & 0o777, 0o600);
    let marker = std::process::Command::new("xattr")
        .args(["-p", "com.apple.quarantine"])
        .arg(dest)
        .output()?;
    assert!(marker.status.success() && !marker.stdout.is_empty());
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn mbox_with_html_fallback_and_encoded_takeout_labels() -> Result<()> {
    use std::fs;
    let db = Store::memory()?;
    let path = std::env::temp_dir().join(format!("{}.mbox", unique()));
    let corpus = concat!(
        "From sender@example.test Mon May 01 10:00:00 2023\n",
        "From: Sender <sender@example.test>\nSubject: Alpha\nX-Gmail-Labels: Inbox,Unread,=?UTF-8?B?5bel5L2c?=\nMessage-ID: <a@example.test>\n",
        "Content-Type: text/html; charset=utf-8\n\n<html><body><p>报销申请</p></body></html>\n\n",
        "From sender@example.test Mon May 01 10:10:00 2023\n",
        "From: Sender <sender@example.test>\nTo: me@example.test\nSubject: Re: Alpha\n",
        "X-Gmail-Labels: Important,Starred\nMessage-ID: <b@example.test>\nIn-Reply-To: <a@example.test>\n\nConfirmed\n"
    );
    fs::write(&path, corpus)?;
    assert_eq!(mailgull::mime::import(&db, std::slice::from_ref(&path))?, 2);
    assert_eq!(mailgull::mime::import(&db, std::slice::from_ref(&path))?, 0);
    assert_eq!(db.thread(1)?.len(), 2);
    assert!(db.message(1)?.text.contains("报销申请"));
    assert!(db.message(2)?.has(bits::STAR));
    assert!(db.message(2)?.has(bits::IMPORTANT));
    assert!(db.labels()?.iter().any(|(_, name)| name == "工作"));
    fs::remove_file(path)?;
    Ok(())
}

#[test]
fn mailbox_index_migrates_and_preserves_bit_63_delete_and_rollback() -> Result<()> {
    use mailgull::search::Index;
    let dir = std::env::temp_dir().join(format!("mailgull-migration-{}", unique()));
    let file = dir.join("inbox.sqlite");
    {
        let db = Store::open(&file)?;
        db.transaction(|db| {
            for i in 1..=193 {
                let uid = format!("t{i}");
                let mut m = mail(&uid);
                m.to = "me@example.test, Me <me@example.test>".into();
                assert_eq!(db.upsert(&m)?, i);
            }
            Ok(())
        })?;
        db.integrity()?;
        // Simulate a prior schema before block indexing.
        db.conn.execute_batch("DROP TRIGGER address_insert; DROP TRIGGER address_delete; DROP TABLE address_masks; PRAGMA user_version=3;")?;
    }
    {
        let db = Store::open(&file)?;
        db.integrity()?;
        let mut idx = Index::load(&db)?;
        assert_eq!(
            idx.matching_ids(&db, "to:me@example.test")?,
            (1..=193).collect::<Vec<_>>()
        );
        for i in [63, 64, 127, 128, 191, 192] {
            db.remove(&format!("t{i}"))?;
        }
        let expected = idx.matching_ids(&db, "to:me@example.test")?;
        assert_eq!(expected.len(), 187);
        assert!(!expected.contains(&63));
        assert!(!expected.contains(&128));
        let failed: Result<()> = db.transaction(|db| {
            db.remove("t17")?;
            anyhow::bail!("rollback")
        });
        assert!(failed.is_err());
        db.integrity()?;
        db.conn
            .execute("DELETE FROM address_masks WHERE role='to'", [])?;
        assert!(db.integrity().is_err());
        db.rebuild_index()?;
        db.integrity()?;
        assert_eq!(idx.matching_ids(&db, "to:me@example.test")?, expected);
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn editing_auto_saved_content_does_not_allocate_unbounded_search_ids() -> Result<()> {
    let db = Store::memory()?;
    let mut d = Draft {
        to: "draft@example.test".into(),
        body: "v1".into(),
        ..Draft::blank()
    };
    db.save_draft(&d)?;
    for i in 2..=150 {
        d.body = format!("saved revision {i}");
        db.save_draft(&d)?;
    }
    let id = db.upsert(&mail("next"))?;
    assert_eq!(id, 2);
    let mut idx = mailgull::search::Index::load(&db)?;
    assert!(idx.matching_ids(&db, "revision 149")?.is_empty());
    assert_eq!(idx.matching_ids(&db, "revision 150")?, vec![1]);
    Ok(())
}

#[test]
fn draft_attachment_snapshot_survives_edit_move_restart_undo_and_delivery() -> Result<()> {
    use mailgull::{draft_files, mime, outbox};
    use std::fs;
    let home = std::env::temp_dir().join(unique());
    let account = "author@example.test";
    let db_file = home.join("account-a/mail.sqlite");
    let other = Store::open(&home.join("account-b/mail.sqlite"))?;
    let original = home.join("项目草案.txt");
    let data = b"initial content";
    fs::write(&original, data)?;
    let mut draft = Draft {
        to: "only@example.test".into(),
        subject: "Attachment".into(),
        ..Draft::blank()
    };
    let saved;
    {
        let db = Store::open(&db_file)?;
        db.save_settings(&Settings::with_account(account))?;
        draft.files = draft_files::stage(&db, &draft, &[original.clone(), original.clone()])?;
        assert_eq!(draft.files.len(), 1);
        saved = draft.files[0].clone();
        assert_ne!(saved, original);
        assert_eq!(saved.file_name(), original.file_name());
        assert!(draft_files::stage(&db, &draft, std::slice::from_ref(&original))?.is_empty());
        db.save_edited_draft(&mut draft)?;
        fs::write(&original, b"change after selection")?;
        assert_eq!(fs::read(&saved)?, data);
        draft_files::release(&other, &draft);
        assert!(saved.exists());
        draft_files::release_one(&db, &draft.id, &original);
        assert!(original.exists());
        fs::remove_file(&original)?;
    }
    {
        let db = Store::open(&db_file)?;
        let draft = db.drafts()?.remove(0);
        assert!(saved.exists());
        let raw = mime::build(&draft, account, "check@example.test")?;
        let parsed = mime::parse(&raw)?;
        assert_eq!(parsed.parts[0].data, data);
        fs::write(&saved, b"modified stored copy")?;
        assert!(outbox::schedule(&db, &draft, account, now()).is_err());
        assert!(outbox::list(&db)?.is_empty());
        assert_eq!(db.drafts()?.len(), 1);
        fs::write(&saved, data)?;
        let pending = outbox::schedule(&db, &draft, account, now() + 600)?;
        assert!(saved.exists());
        let restored = outbox::cancel(&db, pending)?;
        assert_eq!(fs::read(&restored.files[0])?, data);
        struct Receipt;
        impl mailgull::gmail::Api for Receipt {
            fn call(
                &mut self,
                method: &str,
                path: &str,
                body: Option<&serde_json::Value>,
            ) -> Result<mailgull::gmail::Reply> {
                assert_eq!((method, path), ("POST", "messages/send"));
                assert!(body.unwrap()["raw"].is_string());
                Ok(mailgull::gmail::Reply {
                    code: 200,
                    data: serde_json::json!({"id":"receipt-1"}),
                })
            }
        }
        outbox::schedule(&db, &restored, account, now() - 10)?;
        assert_eq!(
            outbox::process_next(&db, &mut Receipt)?.as_deref(),
            Some("send")
        );
        assert!(outbox::list(&db)?.is_empty());
        assert!(!saved.exists());
        let id = db.ids("SELECT id FROM mail WHERE subject='Attachment'", [])?[0];
        assert_eq!(db.attachment(id, 0)?, data);
    }
    drop(other);
    fs::remove_dir_all(home)?;
    Ok(())
}

#[test]
fn draft_attachment_rejects_oversize_and_links_without_partial_files() -> Result<()> {
    use mailgull::draft_files::{LIMIT, stage};
    use std::{fs, os::unix::fs::symlink};
    let home = std::env::temp_dir().join(unique());
    let db = Store::open(&home.join("acct/mail.sqlite"))?;
    let small = home.join("s.txt");
    let big = home.join("huge.bin");
    let link = home.join("link");
    let f = fs::File::create(&big)?;
    f.set_len(LIMIT + 1)?;
    fs::write(&small, "test")?;
    symlink(&small, &link)?;
    let draft = Draft::blank();
    assert!(stage(&db, &draft, &[small.clone(), big]).is_err());
    assert!(stage(&db, &draft, &[link]).is_err());
    assert!(stage(&db, &draft, std::slice::from_ref(&home)).is_err());
    assert_eq!(
        fs::read_dir(home.join("acct/draft-files").join(&draft.id))?.count(),
        0
    );
    assert_eq!(fs::read_to_string(&small)?, "test");
    drop(db);
    fs::remove_dir_all(home)?;
    Ok(())
}

#[test]
fn import_skips_invalid_entries_and_resumes_after_oversized_lines() -> Result<()> {
    use mailgull::mime::import_with_progress;
    use std::{
        fs,
        io::{Seek, SeekFrom, Write},
    };
    let root = std::env::temp_dir().join(format!("mailgull-archive-{}", unique()));
    fs::create_dir(&root)?;
    let db = Store::memory()?;
    let path = root.join("letters.mbox");
    let mut file = fs::File::create(&path)?;
    let sep = "From sender@example.test Mon May 01 10:00:00 2023\n";
    write!(
        file,
        "{sep}Subject: Alpha\nMessage-ID: <id1@test>\n\n>From a person\n>>From a book\n{sep}{sep}Subject: Too large\n\n"
    )?;
    file.seek(SeekFrom::Current(64 << 20))?;
    write!(file, "end\n{sep}Subject: Bravo\nMessage-ID: <id2@test>\n\n")?;
    // A long line can start with a fake separator in a subsequent read chunk.
    file.write_all(&vec![b'x'; 65536])?;
    write!(file, "From this is the same line\nlast line")?;
    drop(file);
    let empty = root.join("empty.eml");
    fs::write(&empty, [])?;
    let missing = root.join("no-such-file.eml");
    let paths = [missing, path, empty];
    let result = import_with_progress(&db, &paths, |_| {})?;
    assert_eq!((result.added, result.skipped, result.duplicates), (2, 4, 0));
    assert_eq!(db.message(1)?.text, "From a person\n>From a book\n");
    assert_eq!(db.message(2)?.subject, "Bravo");
    assert!(
        db.message(2)?
            .text
            .ends_with("From this is the same line\nlast line")
    );
    let extra = root.join("new.eml");
    fs::write(&extra, "Subject: Another\n\nBody")?;
    let report = import_with_progress(&db, &[extra.clone(), extra], |_| {})?;
    assert_eq!((report.added, report.duplicates, report.skipped), (1, 1, 0));
    db.integrity()?;
    fs::remove_dir_all(root)?;
    Ok(())
}
