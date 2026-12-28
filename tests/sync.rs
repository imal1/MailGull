use anyhow::{Result, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mailgull::{
    gmail::{self, Api, Reply},
    model::*,
    outbox,
    store::Store,
};
use serde_json::{Value, json};
use std::collections::VecDeque;
#[derive(Default)]
struct Mock {
    data: VecDeque<(&'static str, i32, Value)>,
    calls: Vec<String>,
    bodies: Vec<Option<Value>>,
}
impl Mock {
    fn push(&mut self, key: &'static str, code: i32, v: Value) {
        self.data.push_back((key, code, v));
    }
}
impl Api for Mock {
    fn call(&mut self, method: &str, path: &str, data: Option<&Value>) -> Result<Reply> {
        self.calls.push(format!("{method} {path}"));
        self.bodies.push(data.cloned());
        let (prefix, code, data) = self.data.pop_front().expect("unexpected Gmail call");
        assert!(path.starts_with(prefix), "{prefix} vs {path}");
        if code == 0 {
            bail!("offline");
        }
        Ok(Reply { code, data })
    }
}
fn raw() -> Value {
    let data=URL_SAFE_NO_PAD.encode(b"From: test@example.test\r\nTo: dest@example.test\r\nSubject: Welcome\r\nMessage-ID: <hello@mail.test>\r\n\r\nBonjour");
    json!({"id":"g1","threadId":"a","raw":data,"historyId":"10","labelIds":["INBOX","UNREAD"]})
}
#[test]
fn snapshot_and_incremental() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    api.push("profile", 200, json!({"historyId":"9"}));
    api.push(
        "messages?",
        200,
        json!({"messages":[{"id":"g1"}],"nextPageToken":"abc"}),
    );
    api.push("messages/g1", 200, raw());
    api.push("messages?", 200, json!({}));
    assert!(gmail::sync(&db, &mut api, |_| true)?.full);
    assert_eq!(db.get("history_id")?.as_deref(), Some("9"));
    db.modify(&[1], &Delta::new(&["STARRED"], &["UNREAD"]), true)?;
    api.push(
        "history?",
        200,
        json!({"historyId":"12","history":[{"labelsAdded":[{"message":{"id":"g1"}}]}]}),
    );
    api.push(
        "messages/g1?format=minimal",
        200,
        json!({"id":"g1","labelIds":["INBOX","UNREAD","IMPORTANT"]}),
    );
    gmail::sync(&db, &mut api, |_| true)?;
    let msg = db.message(1)?;
    assert!(msg.has(bits::STAR) && msg.has(bits::IMPORTANT) && !msg.has(bits::UNREAD));
    api.push("messages/g1/modify", 200, json!({}));
    outbox::process_next(&db, &mut api)?;
    api.push(
        "history?",
        200,
        json!({"historyId":"15","history":[{"messagesDeleted":[{"message":{"id":"g1"}}]}]}),
    );
    gmail::sync(&db, &mut api, |_| true)?;
    assert!(db.message(1).is_err());
    assert_eq!(db.get("history_id")?.as_deref(), Some("15"));
    Ok(())
}
#[test]
fn invalid_cursor_partial_resync_never_prunes() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    db.set("history_id", "1")?;
    db.upsert(&Message {
        uid: "existing".into(),
        thread: "old".into(),
        ..Message::default()
    })?;
    api.push("history?", 404, json!({}));
    api.push("profile", 200, json!({"historyId":"30"}));
    api.push("messages?", 200, json!({"messages":[{"id":"g1"}]}));
    api.push("messages/g1", 0, json!({}));
    assert!(gmail::sync(&db, &mut api, |_| true).is_err());
    assert!(db.message(1).is_ok());
    api.push("profile", 200, json!({"historyId":"35"}));
    api.push("messages?", 200, json!({"messages":[{"id":"g1"}]}));
    api.push("messages/g1", 200, raw());
    gmail::sync(&db, &mut api, |_| true)?;
    assert!(db.message(1).is_err());
    assert_eq!(db.get("history_id")?.as_deref(), Some("35"));
    Ok(())
}
#[test]
fn undo_and_ambiguous_send() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    let d = Draft {
        to: "t@example.test".into(),
        body: "test".into(),
        ..Draft::blank()
    };
    db.save_draft(&d)?;
    let id = outbox::schedule(&db, &d, "test@example.test", now() + 600)?;
    assert!(db.drafts()?.is_empty());
    assert!(outbox::process_next(&db, &mut api)?.is_none());
    outbox::cancel(&db, id)?;
    assert_eq!(db.drafts()?.len(), 1);
    let id = outbox::schedule(&db, &d, "test@example.test", now() - 1)?;
    api.push("messages/send", 0, json!({}));
    assert!(outbox::process_next(&db, &mut api).is_err());
    assert_eq!(outbox::list(&db)?[0].status, "verify");
    assert!(outbox::process_next(&db, &mut api)?.is_none());
    assert!(outbox::retry(&db, id).is_err());
    api.push("messages?", 200, json!({"messages":[{"id":"sent"}]}));
    assert!(outbox::check_uncertain(&db, &mut api, id)?);
    assert!(outbox::list(&db)?.is_empty());
    assert_eq!(
        api.calls
            .iter()
            .filter(|s| s.contains("messages/send"))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn changing_remote_draft_never_overwrites_newer_message() -> Result<()> {
    let mut api = Mock::default();
    let db = Store::memory()?;
    let address = "local@example.test";
    let mut d = Draft {
        body: "第一版".into(),
        ..Draft::blank()
    };
    db.save_draft(&d)?;
    // A draft may have no recipient at all. It must still never be sent.
    assert!(outbox::schedule(&db, &d, address, now()).is_err());
    api.push("drafts", 200, json!({"id":"draft-A","message":{"id":"m1"}}));
    let (gid, version) = gmail::save_remote_draft(&mut api, &d, address)?;
    assert_eq!(api.calls, ["POST drafts"]);
    d.body = "本机离线修改".into();
    d.to = "foo@example.test".into();
    db.save_draft(&d)?;
    db.link_draft(&d.id, &gid, &version)?;
    let mut d = db.drafts()?.remove(0);
    assert_eq!(d.body, "本机离线修改");
    api.push(
        "drafts/draft-A?format=minimal",
        200,
        json!({"id":"draft-A","message":{"id":"m2"}}),
    );
    assert!(gmail::save_remote_draft(&mut api, &d, address).is_err());
    assert_eq!(api.calls.len(), 2);
    api.push(
        "drafts/draft-A?format=minimal",
        200,
        json!({"id":"draft-A","message":{"id":"m2"}}),
    );
    let id = outbox::schedule(&db, &d, address, now() - 1)?;
    assert!(outbox::process_next(&db, &mut api).is_err());
    assert!(api.calls.iter().all(|s| !s.contains("/send")));
    let saved = outbox::cancel(&db, id)?;
    assert_eq!(saved.body, d.body);
    // Match a Gmail draft read while offline using the immutable message ID.
    d.gmail_id.clear();
    d.gmail_version = "m2".into();
    api.push(
        "drafts?maxResults=500",
        200,
        json!({"drafts":[{"id":"other","message":{"id":"another"}}],"nextPageToken":"next"}),
    );
    api.push(
        "drafts?maxResults=500&pageToken=next",
        200,
        json!({"drafts":[{"id":"draft-A","message":{"id":"m2"}}]}),
    );
    api.push(
        "drafts/draft-A?format=minimal",
        200,
        json!({"id":"draft-A","message":{"id":"m2"}}),
    );
    api.push(
        "drafts/draft-A",
        200,
        json!({"id":"draft-A","message":{"id":"m3"}}),
    );
    let (gid, version) = gmail::save_remote_draft(&mut api, &d, address)?;
    assert_eq!(version, "m3");
    assert_eq!(api.calls.last().unwrap(), "PUT drafts/draft-A");
    db.link_draft(&d.id, &gid, &version)?;
    let linked = db.drafts()?.remove(0);
    outbox::schedule(&db, &linked, address, now() - 1)?;
    api.push(
        "drafts/draft-A?format=minimal",
        200,
        json!({"id":"draft-A","message":{"id":"m3"}}),
    );
    api.push("drafts/send", 200, json!({"id":"sent"}));
    assert_eq!(
        outbox::process_next(&db, &mut api)?.as_deref(),
        Some("send")
    );
    assert_eq!(api.calls.last().unwrap(), "POST drafts/send");
    Ok(())
}
#[test]
fn move_to_trash_and_restore_with_deduplicated_changes() -> Result<()> {
    let mut api = Mock::default();
    let db = Store::memory()?;
    let id = db.upsert(&Message {
        uid: "abc".into(),
        thread: "t".into(),
        labels: vec!["INBOX".into()],
        ..Default::default()
    })?;
    let trash = Delta::new(&["TRASH"], &["INBOX", "SPAM"]);
    for _ in 0..2 {
        db.modify(&[id], &trash, true)?;
    }
    assert_eq!(db.ids("SELECT id FROM work", [])?.len(), 1);
    db.modify(&[id], &Delta::new(&["INBOX"], &["TRASH", "SPAM"]), true)?;
    for path in [
        "messages/abc/trash",
        "messages/abc/modify",
        "messages/abc/untrash",
        "messages/abc/modify",
    ] {
        api.push(path, 200, json!({}));
    }
    outbox::process_next(&db, &mut api)?;
    outbox::process_next(&db, &mut api)?;
    assert_eq!(api.calls.len(), 4);
    assert!(db.message(id)?.has(bits::INBOX));
    Ok(())
}

#[test]
fn interrupted_snapshot_resumes_at_unfinished_message_and_protects_new_sends() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    db.upsert(&Message {
        uid: "gone".into(),
        thread: "old".into(),
        ..Message::default()
    })?;
    api.push("profile", 200, json!({"historyId":"123"}));
    api.push(
        "messages?",
        200,
        json!({"messages":[{"id":"g1"}],"nextPageToken":"abc"}),
    );
    api.push("messages/g1", 200, raw());
    api.push(
        "messages?",
        200,
        json!({"messages":[{"id":"g1"},{"id":"g2"}]}),
    );
    api.push("messages/g2", 0, json!({}));
    assert!(gmail::sync(&db, &mut api, |_| true).is_err());
    assert_eq!(db.get("snapshot_page")?.as_deref(), Some("abc"));
    assert_eq!(db.get("history_id")?, None);
    assert!(db.message(1).is_ok());
    db.upsert(&Message {
        uid: "just-sent".into(),
        thread: "sent".into(),
        ..Message::default()
    })?;
    api.push(
        "messages?includeSpamTrash=true&maxResults=500&pageToken=abc",
        200,
        json!({"messages":[{"id":"g1"},{"id":"g2"}]}),
    );
    let mut second = raw();
    second["id"] = json!("g2");
    api.push("messages/g2", 200, second);
    assert_eq!(gmail::sync(&db, &mut api, |_| true)?.checked, 2);
    assert_eq!(
        api.calls
            .iter()
            .filter(|s| s.contains("messages/g1"))
            .count(),
        1
    );
    assert!(db.message(1).is_err());
    assert_eq!(db.message(3)?.uid, "just-sent");
    assert_eq!(db.get("snapshot_page")?, None);
    assert_eq!(db.get("history_id")?.as_deref(), Some("123"));
    Ok(())
}
#[test]
fn malformed_snapshot_and_wrong_identity_leave_messages_intact() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    db.save_settings(&Settings::with_account("a@example.test"))?;
    db.upsert(&Message {
        uid: "keep".into(),
        thread: "old".into(),
        ..Message::default()
    })?;
    api.push(
        "profile",
        200,
        json!({"historyId":"1","emailAddress":"b@example.test"}),
    );
    assert!(gmail::sync(&db, &mut api, |_| true).is_err());
    api.push(
        "profile",
        200,
        json!({"historyId":"1","emailAddress":"a@example.test"}),
    );
    api.push("messages?", 200, json!({"messages":"bad response"}));
    assert!(gmail::sync(&db, &mut api, |_| true).is_err());
    assert!(db.message(1).is_ok());
    Ok(())
}

fn pref_responses(api: &mut Mock) {
    api.push(
        "labels",
        200,
        json!({"labels":[{"type":"user","name":"公司/订单","id":"l1","color":{"backgroundColor":"#285bac"}}]}),
    );
    api.push("settings/sendAs",200,json!({"sendAs":[{"verificationStatus":"accepted","sendAsEmail":"own@example.test"},{"verificationStatus":"pending","sendAsEmail":"not-mine@example.test"}]}));
    api.push("settings/filters",200,json!({"filter":[{"id":"f","criteria":{"hasAttachment":true,"subject":"费用","negatedQuery":"from:sales","sizeComparison":"smaller","size":10042},"action":{"addLabelIds":["l1"],"removeLabelIds":["INBOX"],"forward":"office@example.test"}}]}));
    api.push("settings/vacation",200,json!({"enableAutoReply":true,"responseSubject":"OOO","responseBodyHtml":"<div>你好</div><p>下周回复</p>","restrictToContacts":true,"restrictToDomain":true,"endTime":"4102444800123"}));
}
#[test]
fn stale_local_save_and_background_sync_preserve_replies_and_rules() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    let mut old = Settings::with_account("me@example.test");
    db.save_settings(&old)?;
    pref_responses(&mut api);
    gmail::load_preferences(&db, &mut api)?;
    assert!(api.calls.iter().all(|s| s.starts_with("GET ")));
    old.dark = true;
    old.undo = 30;
    let s = db.save_local_preferences(&old)?;
    assert_eq!(s.aliases, ["own@example.test"]);
    assert_eq!(s.filters[0].id, "f");
    assert!(s.filters[0].query.contains("smaller:10042"));
    assert_eq!(s.filters[0].changes.add, ["l1"]);
    assert_eq!(s.filters[0].forward, "office@example.test");
    assert!(s.vacation.restrict_to_contacts && s.vacation.restrict_to_domain && s.dark);
    assert_eq!(s.vacation.body(), "你好\n下周回复");
    let end = &s.vacation.end_time;
    assert_eq!(&Vacation::edit_time(&Vacation::show_time(end), end)?, end);
    let mut away = s.vacation;
    away.enable_auto_reply = false;
    outbox::save_vacation(&db, away.clone())?;
    away.response_subject = "换个标题".to_owned();
    outbox::save_vacation(&db, away.clone())?;
    pref_responses(&mut api);
    gmail::load_preferences(&db, &mut api)?;
    assert_eq!(db.settings()?.vacation, away);
    let json: String =
        db.conn
            .query_row("SELECT data FROM work WHERE kind='vacation'", [], |r| {
                r.get(0)
            })?;
    let payload: Value = serde_json::from_str(&json)?;
    assert_eq!(payload["restrictToDomain"], true);
    assert_eq!(payload["restrictToContacts"], true);
    assert_eq!(payload["endTime"], "4102444800123");
    api.push("settings/vacation", 200, json!({}));
    outbox::process_next(&db, &mut api)?;
    assert!(outbox::process_next(&db, &mut api)?.is_none());
    assert_eq!(
        api.calls.iter().filter(|s| s.starts_with("PUT ")).count(),
        1
    );
    Ok(())
}
#[test]
fn preflight_failure_and_rate_limit_never_count_as_sent() -> Result<()> {
    struct Unavailable;
    impl Api for Unavailable {
        fn prepare_send(&mut self) -> Result<()> {
            bail!("keychain unavailable")
        }
        fn call(&mut self, _: &str, _: &str, _: Option<&Value>) -> Result<Reply> {
            panic!("must not send")
        }
    }
    let db = Store::memory()?;
    let d = Draft {
        to: "foo@example.test".into(),
        body: "预先检查".into(),
        ..Draft::blank()
    };
    let id = outbox::schedule(&db, &d, "me@example.test", now())?;
    assert!(outbox::process_next(&db, &mut Unavailable).is_err());
    let failed = outbox::list(&db)?.pop().unwrap();
    assert_eq!(failed.status, "pending");
    assert!(failed.due > now());
    let mut api = Mock::default();
    api.push("messages/send", 429, json!({}));
    db.conn.execute("UPDATE work SET due=0 WHERE id=?", [id])?;
    assert!(outbox::process_next(&db, &mut api).is_err());
    assert_eq!(outbox::list(&db)?[0].status, "pending");
    assert_eq!(outbox::cancel(&db, id)?.body, d.body);
    Ok(())
}

#[test]
fn pending_label_failure_is_visible_and_ordered() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    let id = db.upsert(&Message {
        uid: "m1".into(),
        thread: "t".into(),
        labels: vec!["INBOX".into()],
        ..Message::default()
    })?;
    db.modify(&[id], &Delta::new(&["STARRED"], &[]), true)?;
    db.modify(&[id], &Delta::new(&[], &["STARRED"]), true)?;
    db.conn
        .execute("UPDATE work SET attempts=7 WHERE id=1", [])?;
    api.push("messages/m1/modify", 403, json!({}));
    assert!(outbox::process_next(&db, &mut api).is_err());
    let issues = outbox::sync_issues(&db)?;
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].status, "failed");
    assert!(outbox::process_next(&db, &mut api)?.is_none());
    outbox::retry(&db, issues[0].id)?;
    for _ in 0..2 {
        api.push("messages/m1/modify", 200, json!({}));
        outbox::process_next(&db, &mut api)?;
    }
    assert!(outbox::sync_issues(&db)?.is_empty());
    assert!(!db.message(id)?.has(bits::STAR));
    Ok(())
}

#[test]
fn custom_label_updates_and_removal_preserve_mail_and_unrelated_pending_work() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    api.push("labels", 200, json!({"id":"Label_321","name":"公司/发票"}));
    let id = gmail::save_label(&mut api, None, "公司/发票", "#285bac")?;
    let mail = Message {
        uid: "g1".into(),
        thread: "t1".into(),
        subject: "invoice".into(),
        labels: vec!["INBOX".into(), "UNREAD".into()],
        ..Default::default()
    };
    db.upsert(&mail)?;
    let ids = db.ids("SELECT id FROM mail", [])?;
    db.save_label(&id, "公司/发票", "#285bac", &ids, true)?;
    assert_eq!(db.label_color(&id)?, "#285bac");
    let mut index = mailgull::search::Index::load(&db)?;
    assert_eq!(index.matching_ids(&db, "label:公司/发票")?, ids);
    api.push("labels/Label_321", 200, json!({"id":"Label_321"}));
    gmail::save_label(&mut api, Some(&id), "工作/财务", "")?;
    db.save_label(&id, "工作/财务", "", &[], true)?;
    assert_eq!(db.label_color(&id)?, "#285bac");
    assert!(index.matching_ids(&db, "label:公司/发票")?.is_empty());
    assert_eq!(index.matching_ids(&db, "label:工作/财务")?, ids);
    db.edit_settings(|s| {
        s.filters.push(Rule {
            id: "f1".into(),
            query: "invoice".into(),
            changes: Delta::new(&[&id], &[]),
            ..Default::default()
        })
    })?;
    assert!(db.check_remove_label(&id).is_err());
    db.edit_settings(|s| s.filters.clear())?;
    db.modify(&ids, &Delta::new(&["IMPORTANT"], &[&id, "UNREAD"]), true)?;
    db.modify(&ids, &Delta::new(&[&id], &[]), true)?;
    assert!(gmail::delete_label(&mut api, "INBOX").is_err());
    assert!(gmail::delete_label(&mut api, "local:case").is_err());
    assert!(db.remove_label("INBOX").is_err());
    api.push("labels/Label_321", 204, Value::Null);
    gmail::delete_label(&mut api, &id)?;
    db.remove_label(&id)?;
    assert_eq!(
        api.calls,
        [
            "POST labels",
            "PATCH labels/Label_321",
            "DELETE labels/Label_321"
        ]
    );
    assert!(db.labels()?.is_empty());
    assert!(index.matching_ids(&db, "has:userlabels")?.is_empty());
    assert_eq!(index.matching_ids(&db, "in:inbox is:important")?, ids);
    assert_eq!(db.message(ids[0])?.subject, "invoice");
    let queued: Vec<String> = db
        .conn
        .prepare("SELECT data FROM work")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(queued.len(), 1);
    let delta: Delta = serde_json::from_str(&queued[0])?;
    assert_eq!(delta.add, ["IMPORTANT"]);
    assert_eq!(delta.remove, ["UNREAD"]);
    Ok(())
}

#[test]
fn partial_history_cannot_advance_cursor_or_strip_local_labels() -> Result<()> {
    let db = Store::memory()?;
    db.set("history_id", "14")?;
    let id = db.upsert(&Message {
        uid: "g1".into(),
        thread: "t".into(),
        labels: vec!["INBOX".into(), "local:takeout:work".into()],
        ..Default::default()
    })?;
    for bad in [
        json!({"historyId":"15","history":{}}),
        json!({"historyId":"15","history":[{"messagesDeleted":[{"message":{}}]}]}),
        json!({"historyId":"15","nextPageToken":1}),
        json!({"historyId":""}),
        json!({"historyId":"15","history":[{"labelsAdded":false}]}),
    ] {
        let mut api = Mock::default();
        api.push("history?", 200, bad);
        assert!(gmail::sync(&db, &mut api, |_| true).is_err());
        assert_eq!(db.get("history_id")?.as_deref(), Some("14"));
    }
    let mut api = Mock::default();
    for page in ["token-a", "token-b", "token-a"] {
        api.push(
            "history?",
            200,
            json!({"historyId":"16","nextPageToken":page}),
        );
    }
    assert!(gmail::sync(&db, &mut api, |_| true).is_err());
    assert_eq!(db.get("history_id")?.as_deref(), Some("14"));
    let history = json!({"historyId":"17","history":[{"labelsRemoved":[{"message":{"id":"g1"}}]}]});
    api.push("history?", 200, history.clone());
    api.push(
        "messages/g1?format=minimal",
        200,
        json!({"id":"g1","labelIds":"bad"}),
    );
    assert!(gmail::sync(&db, &mut api, |_| true).is_err());
    assert!(db.message(id)?.has(bits::INBOX));
    assert_eq!(db.get("history_id")?.as_deref(), Some("14"));
    api.push("history?", 200, history);
    api.push(
        "messages/g1?format=minimal",
        200,
        json!({"id":"g1","labelIds":["STARRED"]}),
    );
    gmail::sync(&db, &mut api, |_| true)?;
    let mail = db.message(id)?;
    assert!(!mail.has(bits::INBOX) && mail.has(bits::STAR));
    assert!(mail.labels.iter().any(|tag| tag == "local:takeout:work"));
    assert_eq!(db.get("history_id")?.as_deref(), Some("17"));
    Ok(())
}

#[test]
fn autosaves_preserve_completed_upload_and_explicit_unlink() -> Result<()> {
    let db = Store::memory()?;
    let mut editor = Draft {
        body: "第一版".into(),
        ..Draft::blank()
    };
    db.save_edited_draft(&mut editor)?;
    db.link_draft(&editor.id, "g-draft", "m-1")?;
    editor.body += "，还在编辑";
    db.save_edited_draft(&mut editor)?;
    assert_eq!(editor.gmail_id, "g-draft");
    assert_eq!(editor.gmail_version, "m-1");
    db.link_draft(&editor.id, "g-draft", "m-2")?;
    editor.body += "，修订后";
    db.save_edited_draft(&mut editor)?;
    let saved = db.drafts()?.remove(0);
    assert_eq!(saved.gmail_version, "m-2");
    assert_eq!(saved.body, "第一版，还在编辑，修订后");
    db.link_draft(&editor.id, "", "")?;
    db.save_edited_draft(&mut editor)?;
    assert!(editor.gmail_version.is_empty());
    assert!(editor.gmail_id.is_empty());
    db.discard_draft(&editor.id)?;
    assert!(db.link_draft(&editor.id, "g-draft", "m-3").is_err());
    assert!(db.drafts()?.is_empty());
    Ok(())
}

#[test]
fn contradictory_empty_snapshot_must_not_clear_a_mailbox() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    db.upsert(&Message {
        uid: "keep".into(),
        thread: "g1".into(),
        ..Message::default()
    })?;
    for reply in [
        json!({"messages":[]}),
        json!({"messages":[],"resultSizeEstimate":17}),
    ] {
        api.push("profile", 200, json!({"historyId":"1"}));
        api.push("messages?", 200, reply);
        assert!(gmail::sync(&db, &mut api, |_| true).is_err());
        assert_eq!(db.message(1)?.uid, "keep");
        assert!(db.get("history_id")?.is_none());
    }
    api.push("profile", 200, json!({"historyId":"2"}));
    api.push("messages?", 200, json!({"resultSizeEstimate":0}));
    assert!(gmail::sync(&db, &mut api, |_| true)?.full);
    assert!(db.message(1).is_err());
    Ok(())
}

#[test]
fn prolonged_offline_delivery_recovers_without_accelerating_scheduled_mail() -> Result<()> {
    struct Offline;
    impl Api for Offline {
        fn call(&mut self, method: &str, path: &str, _: Option<&Value>) -> Result<Reply> {
            assert_eq!((method, path), ("POST", "messages/send"));
            Err(mailgull::native::TransportFailure(-1009).into())
        }
    }
    let db = Store::memory()?;
    let draft = Draft {
        to: "qa@example.test".into(),
        body: "test1".into(),
        ..Draft::blank()
    };
    let id = outbox::schedule(&db, &draft, "me@example.test", now())?;
    let future = Draft {
        to: "qa@example.test".into(),
        body: "test2".into(),
        ..Draft::blank()
    };
    let due = now() + 86400;
    let scheduled = outbox::schedule(&db, &future, "me@example.test", due)?;
    for _ in 0..15 {
        assert!(outbox::process_next(&db, &mut Offline).is_err());
        let list = outbox::list(&db)?;
        assert_eq!((list[0].id, list[0].status.as_str()), (id, "offline"));
        assert!(list[0].due > now() && list[0].due <= now() + 60);
        assert_eq!((list[1].id, list[1].due), (scheduled, due));
        outbox::resume_offline(&db)?;
    }
    outbox::reset_interrupted(&db)?;
    let mut api = Mock::default();
    api.push(
        "messages/send",
        200,
        json!({"id":"delivered","threadId":"sent"}),
    );
    assert_eq!(
        outbox::process_next(&db, &mut api)?.as_deref(),
        Some("send")
    );
    assert_eq!(outbox::process_next(&db, &mut api)?, None);
    assert_eq!(api.calls, ["POST messages/send"]);
    assert_eq!(outbox::list(&db)?.len(), 1);
    assert_eq!(outbox::cancel(&db, scheduled)?.body, "test2");
    assert_eq!(db.message(1)?.uid, "delivered");
    Ok(())
}

#[test]
fn receipt_and_search_must_be_decisive_before_changing_delivery_state() -> Result<()> {
    for status in [200, 204, 408, 500, 504] {
        let db = Store::memory()?;
        let draft = Draft {
            to: "qa@example.test".into(),
            body: "check the receipt".into(),
            ..Draft::blank()
        };
        let id = outbox::schedule(&db, &draft, "me@example.test", now())?;
        let mut api = Mock::default();
        api.push("messages/send", status, json!({}));
        assert!(outbox::process_next(&db, &mut api).is_err());
        outbox::reset_interrupted(&db)?;
        assert_eq!(outbox::list(&db)?[0].status, "verify");
        for reply in [
            json!({}),
            json!({"messages":[],"resultSizeEstimate":1}),
            json!({"messages":[{}]}),
            json!({"messages":42}),
        ] {
            api.push("messages?", 200, reply);
            assert!(outbox::check_uncertain(&db, &mut api, id).is_err());
            assert!(outbox::retry(&db, id).is_err());
            assert!(outbox::cancel(&db, id).is_err());
            assert_eq!(outbox::process_next(&db, &mut api)?, None);
        }
        api.push("messages?", 200, json!({"resultSizeEstimate":0}));
        assert!(!outbox::check_uncertain(&db, &mut api, id)?);
        assert_eq!(outbox::list(&db)?[0].status, "failed");
        assert_eq!(outbox::process_next(&db, &mut api)?, None);
        assert_eq!(outbox::cancel(&db, id)?.body, draft.body);
        assert_eq!(
            api.calls.iter().filter(|s| s.starts_with("POST")).count(),
            1
        );
    }
    Ok(())
}

#[test]
fn gmail_label_list_uses_cached_colors_and_survives_partial_responses() -> Result<()> {
    let db = Store::memory()?;
    db.save_label("local:takeout", "本机", "#434343", &[], false)?;
    let mut api = Mock::default();
    fn list(api: &mut Mock) {
        api.push("labels",200,json!({"labels":[{"type":"system","id":"INBOX","name":"INBOX"},{"type":"user","id":"l1","name":"项目/甲"}]}));
        api.push("settings/sendAs", 200, json!({}));
        api.push("settings/filters", 200, json!({}));
        api.push("settings/vacation", 200, json!({}));
    }
    list(&mut api);
    api.push(
        "labels/l1?fields=id,color",
        200,
        json!({"id":"l1","color":{"backgroundColor":"#653e9b"}}),
    );
    gmail::load_preferences(&db, &mut api)?;
    assert_eq!(db.label_color("l1")?, "#653e9b");
    list(&mut api);
    gmail::load_preferences(&db, &mut api)?;
    assert_eq!(
        api.calls
            .iter()
            .filter(|q| q.starts_with("GET labels/l1"))
            .count(),
        1
    );
    assert_eq!(db.label_color("l1")?, "#653e9b");
    db.set("label_color_checked", "{}")?;
    list(&mut api);
    api.push("labels/l1?", 503, json!({}));
    gmail::load_preferences(&db, &mut api)?;
    assert_eq!(db.label_color("l1")?, "#653e9b");
    for bad in [
        json!([]),
        json!([{"type":"user","name":"no id"}]),
        json!([{"type":"user","name":"wrong","id":"local:takeout"}]),
    ] {
        api.push("labels", 200, json!({"labels":bad}));
        assert!(gmail::load_preferences(&db, &mut api).is_err());
        assert_eq!(db.label_color("local:takeout")?, "#434343");
        assert_eq!(db.label_color("l1")?, "#653e9b");
    }
    Ok(())
}

#[test]
fn gmail_rule_request_never_discards_local_only_actions_silently() -> Result<()> {
    let mut api = Mock::default();
    let mut rule = Rule {
        query: "from:ann@example.test has:attachment".into(),
        ..Rule::default()
    };
    for tags in [
        vec!["Label_a", "Label_b"],
        vec!["local:takeout"],
        vec!["MUTED", "IMPORTANT"],
        vec!["INBOX"],
    ] {
        rule.changes = Delta::new(&tags, &["INBOX"]);
        assert!(gmail::create_rule(&mut api, &rule).is_err());
    }
    assert!(api.calls.is_empty());
    api.push("settings/filters", 200, json!({"id":"f1"}));
    rule.changes = Delta::new(&["STARRED", "Label_a"], &["UNREAD", "INBOX"]);
    assert_eq!(gmail::create_rule(&mut api, &rule)?, "f1");
    assert_eq!(api.calls, ["POST settings/filters"]);
    assert_eq!(
        api.bodies[0].as_ref().unwrap(),
        &json!({"criteria":{"query":rule.query},
        "action":{"addLabelIds":["STARRED","Label_a"],"removeLabelIds":["UNREAD","INBOX"]}})
    );
    Ok(())
}

#[test]
fn gmail_draft_and_send_request_bodies_preserve_envelope_thread_and_mime() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    let account = "me@example.test";
    db.save_settings(&Settings::with_account(account))?;
    let mut d = Draft {
        to: "Ann <ann@example.test>".into(),
        cc: "cc@example.test".into(),
        bcc: "hidden@example.test".into(),
        thread: "remote-thread".into(),
        subject: "Re: 交付确认".into(),
        body: "收到，谢谢！\n\n> 原始消息".into(),
        in_reply_to: "first@example.test".into(),
        references: vec!["first@example.test".into()],
        ..Draft::blank()
    };
    d.styles
        .toggle(0.."收到".len(), mailgull::rich::BOLD, d.body.len());
    api.push(
        "drafts",
        200,
        json!({"id":"remote-draft","message":{"id":"remote-v1"}}),
    );
    (d.gmail_id, d.gmail_version) = gmail::save_remote_draft(&mut api, &d, account)?;
    db.save_draft(&d)?;
    d.body.push_str("\n仍在本机修改的版本");
    let job = outbox::schedule(&db, &d, account, now())?;
    let expected_mid: String =
        db.conn
            .query_row("SELECT uid FROM work WHERE id=?", [job], |r| r.get(0))?;
    api.push(
        "drafts/remote-draft?format=minimal",
        200,
        json!({"id":"remote-draft","message":{"id":"remote-v1"}}),
    );
    api.push(
        "drafts/send",
        200,
        json!({"id":"receipt-id","threadId":"remote-thread"}),
    );
    outbox::process_next(&db, &mut api)?;
    assert_eq!(
        api.calls,
        [
            "POST drafts",
            "GET drafts/remote-draft?format=minimal",
            "POST drafts/send"
        ]
    );
    assert!(api.bodies[1].is_none());
    for i in [0, 2] {
        let request = api.bodies[i].as_ref().unwrap();
        if i == 2 {
            assert_eq!(request["id"], "remote-draft");
        }
        assert_eq!(request["message"]["threadId"], "remote-thread");
        let decoded = URL_SAFE_NO_PAD.decode(request["message"]["raw"].as_str().unwrap())?;
        let m = mailgull::mime::parse(&decoded)?;
        assert_eq!(m.subject, d.subject);
        assert_eq!(email(&m.from), account);
        assert_eq!(email(&m.to), "ann@example.test");
        assert_eq!(email(&m.cc), "cc@example.test");
        assert_eq!(email(&m.bcc), "hidden@example.test");
        assert_eq!(m.references, d.references);
        assert!(m.html.contains("<strong>收到</strong>"));
        assert_eq!(m.text.contains("仍在本机修改的版本"), i == 2);
        assert!(!m.text.contains("hidden@example.test"));
        if i == 2 {
            assert_eq!(m.rfc_id, expected_mid);
        }
    }
    let id = db.ids("SELECT id FROM mail WHERE uid='receipt-id'", [])?[0];
    assert_eq!(db.message(id)?.thread, "remote-thread");
    assert!(outbox::list(&db)?.is_empty());
    Ok(())
}

#[test]
fn unreadable_mime_keeps_bytes_without_blocking_later_mail() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    api.push("profile", 200, json!({"historyId":"1"}));
    api.push(
        "messages?",
        200,
        json!({"messages":[{"id":"broken"},{"id":"g1"}]}),
    );
    let bytes = b"\r\n\0\xff";
    assert!(mailgull::mime::parse(bytes).is_err());
    api.push("messages/broken",200,json!({"id":"broken","threadId":"t1","labelIds":["INBOX"],"raw":URL_SAFE_NO_PAD.encode(bytes)}));
    api.push("messages/g1", 200, raw());
    let s = gmail::sync(&db, &mut api, |_| true)?;
    assert_eq!(s.checked, 2);
    let broken = db.message(1)?;
    assert_eq!(broken.uid, "broken");
    assert_eq!(broken.parts[0].name, "原始邮件.eml");
    assert_eq!(db.attachment(1, 0)?, bytes);
    assert_eq!(db.message(2)?.subject, "Welcome");
    assert_eq!(db.get("history_id")?.as_deref(), Some("1"));
    for incomplete in [Value::Null, json!(""), json!("@@bad")] {
        api.push("history?",200,json!({"historyId":"2","history":[{"messagesAdded":[{"message":{"id":"incomplete"}}]}]}));
        api.push(
            "messages/incomplete",
            200,
            json!({"id":"incomplete","threadId":"t3","raw":incomplete}),
        );
        assert!(gmail::sync(&db, &mut api, |_| true).is_err());
        assert_eq!(db.get("history_id")?.as_deref(), Some("1"));
        assert!(db.message(3).is_err());
    }
    db.integrity()?;
    Ok(())
}

#[test]
fn history_fallback_respects_muting_removals_and_expired_snapshots() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    db.set("history_id", "99")?;
    for item in [json!({"messages":1}), json!({"messages":[{"id":""}]})] {
        api.push("history?", 200, json!({"historyId":"100","history":[item]}));
        assert!(gmail::sync(&db, &mut api, |_| true).is_err());
        assert_eq!(db.get("history_id")?.as_deref(), Some("99"));
    }
    api.push("history?",200,json!({"historyId":"100","history":[{"messages":[{"id":"g1"},{"id":"g1"}]}],"nextPageToken":""}));
    let mut item = raw();
    item["internalDate"] = json!("1700000000123");
    api.push("messages/g1?format=raw", 200, item);
    assert_eq!(gmail::sync(&db, &mut api, |_| true)?.checked, 1);
    assert_eq!(db.message(1)?.ts, 1700000000);
    db.modify(&[1], &Delta::new(&["MUTED"], &["INBOX"]), false)?;
    api.push(
        "history?",
        200,
        json!({"historyId":"101","history":[{"messages":[{"id":"g1"}]}]}),
    );
    api.push(
        "messages/g1?format=minimal",
        200,
        json!({"id":"g1","labelIds":["INBOX","UNREAD"]}),
    );
    gmail::sync(&db, &mut api, |_| true)?;
    assert!(!db.message(1)?.labels.iter().any(|v| v == "INBOX"));
    db.set("history_id", "")?;
    db.set("snapshot_history", "101")?;
    db.set("snapshot_page", "invalid")?;
    db.set("snapshot_cutoff", "1")?;
    api.push("messages?", 410, json!({}));
    assert!(gmail::sync(&db, &mut api, |_| true).is_err());
    assert_eq!(db.get("snapshot_history")?.as_deref(), Some(""));
    assert_eq!(db.message(1)?.uid, "g1");
    db.set("history_id", "101")?;
    api.push(
        "history?",
        200,
        json!({"historyId":"102","history":[{"messages":[{"id":"g1"}]}]}),
    );
    api.push("messages/g1", 404, json!({}));
    gmail::sync(&db, &mut api, |_| true)?;
    assert!(db.message(1).is_err());
    assert_eq!(db.get("history_id")?.as_deref(), Some("102"));
    Ok(())
}

#[test]
fn remote_preferences_require_consistent_labels_and_idempotent_removal() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    pref_responses(&mut api);
    api.data[2].2["filter"][0]["criteria"] = json!({"size":200,"query":"is:unread"});
    gmail::load_preferences(&db, &mut api)?;
    assert_eq!(db.settings()?.filters[0].query, "is:unread larger:200");
    pref_responses(&mut api);
    let label = api.data[0].2["labels"][0].clone();
    api.data[0].2["labels"].as_array_mut().unwrap().push(label);
    assert!(gmail::load_preferences(&db, &mut api).is_err());
    assert_eq!(db.settings()?.filters[0].query, "is:unread larger:200");
    assert!(gmail::save_label(&mut api, Some("INBOX"), "new", "").is_err());
    for status in [204, 404, 500] {
        api.push("settings/filters/a%2Fb", status, json!({}));
        assert_eq!(gmail::delete_rule(&mut api, "a/b").is_ok(), status != 500);
    }
    api.push("messages/g/trash", 404, json!({}));
    gmail::modify(&mut api, "g", &Delta::new(&["TRASH"], &["UNREAD"]))?;
    gmail::modify(&mut api, "g", &Delta::new(&["local:only"], &[]))?;
    let draft = Draft {
        gmail_version: "lost".into(),
        ..Default::default()
    };
    api.push("drafts?", 200, json!({"drafts":[],"nextPageToken":""}));
    assert!(gmail::current_draft(&mut api, &draft).is_err());
    assert!(api.data.is_empty());
    Ok(())
}

#[test]
fn invalid_and_failed_vacation_changes_never_disappear_silently() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    let mut vacation = Vacation {
        enable_auto_reply: true,
        ..Default::default()
    };
    assert!(outbox::save_vacation(&db, vacation.clone()).is_err());
    vacation.response_body_plain_text = "Away".into();
    vacation.start_time = Some(((now() + 100) * 1000).to_string());
    vacation.end_time = vacation.start_time.clone();
    assert!(outbox::save_vacation(&db, vacation.clone()).is_err());
    assert!(!db.settings()?.vacation.enable_auto_reply);
    assert!(outbox::process_next(&db, &mut api)?.is_none());
    vacation.end_time = Some(((now() + 10000) * 1000).to_string());
    outbox::save_vacation(&db, vacation.clone())?;
    api.push("settings/vacation", 503, json!({}));
    assert!(outbox::process_next(&db, &mut api).is_err());
    assert_eq!(outbox::sync_issues(&db)?[0].subject, "自动回复");
    assert_eq!(db.settings()?.vacation, vacation);
    db.enqueue("unrecognized", "bad", 0, "{}")?;
    assert!(
        outbox::process_next(&db, &mut api)
            .unwrap_err()
            .to_string()
            .contains("未知")
    );
    assert_eq!(outbox::sync_issues(&db)?.len(), 2);
    Ok(())
}

#[test]
fn refused_provider_writes_never_report_a_successful_change() {
    let mut api = Mock::default();
    let denied = json!({"error":{"message":"denied"}});
    let delta = Delta::new(&["STARRED"], &[]);
    let rule = Rule {
        query: "is:unread".into(),
        changes: delta.clone(),
        ..Default::default()
    };
    let draft = Draft {
        subject: "keep text".into(),
        ..Draft::blank()
    };
    for (path, status) in [
        ("messages/m/modify", 403),
        ("labels/l", 403),
        ("labels/l", 503),
        ("settings/vacation", 0),
        ("settings/filters", 403),
        ("drafts", 429),
    ] {
        api.push(path, status, denied.clone());
    }
    assert!(gmail::modify(&mut api, "m", &delta).is_err());
    assert!(gmail::save_label(&mut api, Some("l"), "New", "").is_err());
    assert!(gmail::delete_label(&mut api, "l").is_err());
    assert!(gmail::vacation(&mut api, &Vacation::default()).is_err());
    assert!(gmail::create_rule(&mut api, &rule).is_err());
    assert!(gmail::save_remote_draft(&mut api, &draft, "me@example.test").is_err());
    assert!(api.data.is_empty());
    assert_eq!(draft.subject, "keep text");
    assert!(draft.gmail_id.is_empty());
}

#[test]
fn failed_preference_transaction_and_bad_resume_marker_preserve_prior_state() -> Result<()> {
    let db = Store::memory()?;
    let mut api = Mock::default();
    db.conn.execute_batch("INSERT INTO label_defs VALUES('existing','Stored','');
        CREATE TRIGGER prevent_labels BEFORE INSERT ON label_defs BEGIN SELECT RAISE(ABORT,'read only'); END")?;
    pref_responses(&mut api);
    assert!(gmail::load_preferences(&db, &mut api).is_err());
    assert_eq!(
        db.ids("SELECT count(*) FROM label_defs WHERE uid='existing'", [])?,
        [1]
    );
    assert!(db.settings()?.filters.is_empty());
    db.set("snapshot_history", "20")?;
    db.set("snapshot_page", "cursor")?;
    db.set("snapshot_cutoff", "not a number")?;
    assert!(gmail::sync(&db, &mut api, |_| true).is_err());
    assert_eq!(db.get("snapshot_page")?.as_deref(), Some("cursor"));
    assert!(api.data.is_empty());
    Ok(())
}
