//! Drive the normal background workers through the isolated HTTP bridge.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mailgull::store::base;
use std::fs;
use workflows::{draw, press, reject};

const USER: &str = "sync@example.test";

fn responses() -> Result<()> {
    let raw=URL_SAFE_NO_PAD.encode("From: test@example.test\r\nTo: sync@example.test\r\nSubject: Inbox via API\r\nMessage-ID: <api@example.test>\r\n\r\nMail");
    let mut routes = json!({
        "GET api.github.com/repos/imal1/MailGull/releases/latest":{"token":"qa-token","body":{
            "tag_name":"v999.0.0","html_url":"https://github.com/imal1/MailGull/releases/tag/v999.0.0",
            "assets":[{"name":"MailGull-arm64.zip","size":7,"digest":format!("sha256:{}", "0".repeat(64)),
                "url":"https://api.github.com/repos/imal1/MailGull/releases/assets/1"}]}},
        "GET api.github.com/repos/imal1/MailGull/releases/assets/1":{"token":"qa-token","body":{"a":1}},
        "POST oauth2.googleapis.com/token":{"token":"","body":{"access_token":"qa-access","expires_in":3600}}
    });
    for (method, path, body) in [
        (
            "GET",
            "labels",
            json!({"labels":[{"id":"INBOX","name":"INBOX","type":"system"}]}),
        ),
        (
            "GET",
            "settings/sendAs",
            json!({"sendAs":[{"isPrimary":true,"sendAsEmail":USER}]}),
        ),
        ("GET", "settings/filters", json!({"filter":[]})),
        ("GET", "settings/vacation", json!({"enableAutoReply":false})),
        (
            "GET",
            "profile",
            json!({"emailAddress":USER,"historyId":"20"}),
        ),
        ("GET", "messages", json!({"messages":[{"id":"g1"}]})),
        (
            "GET",
            "messages/g1",
            json!({"id":"g1","threadId":"t1","labelIds":["INBOX","UNREAD"],"raw":raw}),
        ),
        (
            "GET",
            "history",
            json!({"historyId":"22","history":[{"messagesAdded":[{"message":{"id":"g2"}}]}]}),
        ),
        ("GET", "history?failed", json!({"history":"malformed"})),
        (
            "GET",
            "messages/g2",
            json!({"id":"g2","threadId":"t2","labelIds":["INBOX","UNREAD"],
            "raw":URL_SAFE_NO_PAD.encode("From: test@example.test\r\nSubject: New mail\r\nMessage-ID: <change@example.test>\r\n\r\nDelivery")}),
        ),
        ("POST", "messages/g1/modify", json!({})),
        ("POST", "labels", json!({"id":"Label_1"})),
        ("DELETE", "labels/Label_1", json!({})),
        ("POST", "settings/filters", json!({"id":"filter-1"})),
        ("DELETE", "settings/filters/filter-1", json!({})),
        (
            "POST",
            "drafts",
            json!({"id":"draft-1","message":{"id":"version-1"}}),
        ),
        (
            "GET",
            "drafts/draft-1",
            json!({"id":"draft-1","message":{"id":"version-1"}}),
        ),
        (
            "PUT",
            "drafts/draft-1",
            json!({"id":"draft-1","message":{"id":"version-2"}}),
        ),
        ("PUT", "settings/vacation", json!({})),
        (
            "GET",
            "messages?verify",
            json!({"messages":[{"id":"already-sent"}]}),
        ),
        ("POST", "messages/send", json!({"id":"sent-1"})),
    ] {
        routes[format!("{method} gmail.googleapis.com/gmail/v1/users/me/{path}")] =
            json!({"token":"qa-access","body":body});
    }
    fs::write(
        base().join("qa-responses.json"),
        serde_json::to_vec(&routes)?,
    )?;
    Ok(())
}

async fn update_check(window: Handle, cx: &mut AsyncApp) -> Result<()> {
    action(window, Act::OpenRelease, cx)?;
    ensure!(fs::read_to_string(base().join("qa-url"))?.ends_with("/releases"));
    window.update(cx, |a, _, cx| a.set("github_token", "qa-token", cx))?;
    for _ in 0..2 {
        action(window, Act::CheckUpdate, cx)?;
        wait_for(window, cx, "check release", |a| !a.update.checking).await?;
        ensure!(window.update(cx, |a, _, cx| a.update.token_saved
            && a.get("github_token", cx).is_empty()
            && a.update.latest == "v999.0.0")?);
    }
    action(window, Act::OpenRelease, cx)?;
    ensure!(fs::read_to_string(base().join("qa-url"))?.ends_with("/v999.0.0"));
    if update::current_app_bundle().is_ok() {
        // A mismatched digest must keep the app open and remove the entire stage.
        for token in ["", "qa-token"] {
            window.update(cx, |a, _, cx| a.set("github_token", token, cx))?;
            action(window, Act::InstallUpdate, cx)?;
            wait_for(window, cx, "install rejection", |a| !a.update.installing).await?;
            window.update(cx, |a, _, cx| {
                ensure!(
                    a.update.error && a.update.note.contains("SHA-256"),
                    "{}",
                    a.update.note
                );
                ensure!(a.update.downloaded == 7 && a.update.total == 7);
                ensure!(a.get("github_token", cx).is_empty());
                ensure!(a.banner.take().is_some_and(|b| b.bad));
                Ok::<_, anyhow::Error>(())
            })??;
            ensure!(base().join("updates").read_dir()?.next().is_none());
        }
    }
    action(window, Act::ForgetGithubToken, cx)?;
    reject(window, Act::Login, "不允许登录", cx)?;
    Ok(())
}

async fn labels_and_filters(window: Handle, cx: &mut AsyncApp) -> Result<()> {
    reject(window, Act::DeleteLabel, "请先确认", cx)?;
    action(window, Act::Toggle(Popup::LabelEdit), cx)?;
    window.update(cx, |a, _, cx| a.set("label", "bad//label", cx))?;
    reject(window, Act::SaveLabel, "不重复", cx)?;
    window.update(cx, |a, _, cx| a.set("label", "Remote", cx))?;
    press(window, "enter", cx)?;
    wait_for(window, cx, "remote label", |a| {
        a.folders
            .iter()
            .any(|(id, name)| id == "Label_1" && name == "Remote")
    })
    .await?;
    action(window, Act::Toggle(Popup::Rule), cx)?;
    window.update(cx, |a, _, cx| a.set("rule", "is:unread", cx))?;
    reject(window, Act::SaveRule, "执行动作", cx)?;
    for (tag, add) in [
        ("UNREAD", false),
        ("UNREAD", false),
        ("Label_other", true),
        ("Label_1", true),
    ] {
        action(window, Act::RuleAction(tag.into(), add), cx)?;
    }
    ensure!(
        window.update(cx, |a, _, _| a.filter_changes.add == ["Label_1"]
            && a.filter_changes.remove.is_empty())?
    );
    action(window, Act::SaveRule, cx)?;
    wait_for(window, cx, "save rule", |a| {
        a.settings.filters.iter().any(|f| f.id == "filter-1")
    })
    .await?;
    reject(
        window,
        Act::ConfirmRemoveRule("unknown".into()),
        "已移除",
        cx,
    )?;
    reject(window, Act::RemoveRule("filter-1".into()), "请先确认", cx)?;
    action(window, Act::ConfirmRemoveRule("filter-1".into()), cx)?;
    draw(window, cx)?;
    action(window, Act::RemoveRule("filter-1".into()), cx)?;
    wait_for(window, cx, "remove remote rule", |a| {
        a.settings.filters.is_empty()
    })
    .await?;
    action(window, Act::EditLabel("Label_1".into()), cx)?;
    action(window, Act::Toggle(Popup::RemoveLabel), cx)?;
    draw(window, cx)?;
    action(window, Act::DeleteLabel, cx)?;
    wait_for(window, cx, "remove remote label", |a| {
        !a.folders.iter().any(|(id, _)| id == "Label_1")
    })
    .await?;
    Ok(())
}

async fn drafts(window: Handle, cx: &mut AsyncApp) -> Result<()> {
    reject(window, Act::SyncDraft, "先打开草稿", cx)?;
    action(window, Act::Compose, cx)?;
    reject(window, Act::SyncDraft, "请填写草稿", cx)?;
    window.update(cx, |a, _, cx| {
        a.set("to", "receiver@example.test", cx);
        a.set("body", "<plain> body", cx);
    })?;
    action(window, Act::PreviewDraft, cx)?;
    ensure!(fs::read_to_string(base().join("qa-html"))?.contains("&lt;plain&gt;"));
    action(window, Act::ToggleSetting("rich"), cx)?;
    action(window, Act::PreviewDraft, cx)?;
    ensure!(fs::read_to_string(base().join("qa-html"))?.contains("body"));
    let source = base().join("part-1.txt");
    let selection = base().join("qa-selection.json");
    fs::write(&selection, serde_json::to_vec(&[source])?)?;
    action(window, Act::Attach, cx)?;
    wait_for(window, cx, "attach file", |a| !a.file_panel_open).await?;
    action(window, Act::PreviewFile(0), cx)?;
    ensure!(fs::read(fs::read_to_string(base().join("qa-preview"))?)? == [1; 8]);
    reject(window, Act::PreviewFile(1), "附件不可用", cx)?;
    action(window, Act::Detach(0), cx)?;
    fs::remove_file(selection)?;
    for v in ["version-1", "version-2"] {
        window.update(cx, |a, _, cx| a.set("subject", v, cx))?;
        action(window, Act::SyncDraft, cx)?;
        wait_for(window, cx, "upload draft", |a| {
            a.uploading.is_none() && a.draft.as_ref().is_some_and(|d| d.gmail_version == v)
        })
        .await?;
        ensure!(window.update(cx, |a, _, _| a.db.drafts().is_ok_and(|ds| {
            ds.iter()
                .any(|d| d.gmail_id == "draft-1" && d.gmail_version == v)
        }))?);
    }
    action(window, Act::UnlinkDraft, cx)?;
    action(window, Act::Discard, cx)?;
    // Opening a provider draft must keep its revision, thread, formatting,
    // original reply reference and attachment together in the local copy.
    let db = runtime::open_account(USER)?;
    let remote = db.upsert(&Message {
        uid: "server-version".into(),
        thread: "draft-thread".into(),
        to: "test@example.test".into(),
        text: "hello".into(),
        html: "<b>hello</b>".into(),
        labels: vec!["DRAFT".into()],
        headers: BTreeMap::from([("in-reply-to".into(), "<prior@example.test>".into())]),
        parts: vec![Part {
            name: "qa.txt".into(),
            mime: "text/plain".into(),
            size: 4,
            data: b"test".to_vec(),
            ..Default::default()
        }],
        ..Default::default()
    })?;
    action(window, Act::ToggleMore, cx)?;
    action(window, Act::ToggleSetting("dense"), cx)?;
    action(window, Act::Nav("in:draft".into()), cx)?;
    wait_for(window, cx, "remote draft in list", |a| {
        !a.searching && a.page.rows.iter().any(|r| r.id == remote)
    })
    .await?;
    draw(window, cx)?;
    action(window, Act::EditGmail(remote), cx)?;
    let copy = window
        .update(cx, |a, _, _| a.draft.clone())?
        .context("draft copy")?;
    ensure!(
        copy.gmail_version == "server-version"
            && copy.thread == "draft-thread"
            && copy.rich
            && copy.in_reply_to == "prior@example.test"
    );
    ensure!(copy.files.len() == 1 && fs::read(&copy.files[0])? == b"test");
    action(window, Act::Discard, cx)?;
    ensure!(db.message(remote)?.has(DRAFT));
    action(window, Act::Nav("in:inbox".into()), cx)?;
    Ok(())
}

pub(super) async fn run(
    window: Handle,
    rx: &async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    responses()?;
    update_check(window, cx).await.context("update check")?;
    let db = runtime::open_account(USER)?;
    db.edit_settings(|s| {
        s.oauth_client_id = "qa.apps.googleusercontent.com".into();
        s.notifications = true;
        s.undo = 0;
    })?;
    native::put_secret(&format!("gmail:{USER}"), r#"["private","refresh"]"#)?;
    // Resume a large interrupted snapshot, including responses already seen.
    db.set("snapshot_history", "20")?;
    db.set("snapshot_cutoff", "0")?;
    db.set("snapshot_page", "last")?;
    db.conn.execute_batch(
        "WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<4096)
        INSERT INTO seen SELECT 'old-'||n FROM ids",
    )?;
    window.update(cx, |a, _, cx| {
        a.receive(LOCAL.into(), Event::Connected(USER.into()), cx)
    })?;
    wait_for(window, cx, "initial Gmail page", |a| {
        a.account() == USER && a.settings.aliases == [USER] && !a.page.rows.is_empty()
    })
    .await?;
    ensure!(
        db.get("history_id")?.as_deref() == Some("20")
            || db.get("history_id")?.as_deref() == Some("22")
    );
    ensure!(db.ids("SELECT COUNT(*) FROM seen", [])? == [0]);
    window.update(cx, |a, _, cx| {
        a.receive(USER.into(), Event::Connected(USER.into()), cx)
    })?;
    wait_for(window, cx, "renewed worker", |a| {
        a.db.get("history_id").ok().flatten().as_deref() == Some("22")
    })
    .await?;
    wait_for(window, cx, "new mail notification", |_| {
        fs::read_to_string(base().join("qa-notification"))
            .is_ok_and(|id| id == format!("new-{USER}"))
    })
    .await?;
    ensure!(db.ids("SELECT id FROM mail WHERE uid='g2'", [])?.len() == 1);
    ready(window, rx, cx).await?;
    draw(window, cx)?;
    recovery(window, &db, cx).await.context("worker recovery")?;
    labels_and_filters(window, cx)
        .await
        .context("Gmail preferences")?;
    drafts(window, cx).await.context("Gmail draft")?;
    action(window, Act::Vacation, cx)?;
    wait_for(window, cx, "vacation queue", |a| {
        a.db.ids("SELECT id FROM work WHERE kind='vacation'", [])
            .is_ok_and(|ids| ids.is_empty())
    })
    .await?;
    let mut draft = Draft::blank();
    draft.to = "recipient@example.test".into();
    draft.subject = "reconcile".into();
    let id = outbox::schedule(&db, &draft, USER, now() + 3600)?;
    db.conn
        .execute("UPDATE work SET status='verify' WHERE id=?", [id])?;
    reject(window, Act::Disconnect, "待发送", cx)?;
    action(window, Act::Verify(id), cx)?;
    wait_for(window, cx, "verify prior send", |a| {
        a.db.ids("SELECT id FROM work WHERE kind='send'", [])
            .is_ok_and(|ids| ids.is_empty())
    })
    .await?;
    outbox::schedule(&db, &draft, USER, now())?;
    wait_for(window, cx, "send once", |a| {
        a.db.ids("SELECT id FROM mail WHERE uid='sent-1'", [])
            .is_ok_and(|ids| ids.len() == 1)
    })
    .await?;
    action(window, Act::Disconnect, cx)?;
    ready(window, rx, cx).await?;
    ensure!(native::secret(&format!("gmail:{USER}"))?.is_none());
    ensure!(window.update(cx, |a, _, _| a.account() == LOCAL
        && !a.workers.contains_key(USER))?);
    ensure!(
        !base().join("qa-unexpected-request").exists(),
        "unexpected network request"
    );
    db.integrity()
}

async fn recovery(window: Handle, db: &Store, cx: &mut AsyncApp) -> Result<()> {
    db.set("history_id", "failed")?;
    window.update(cx, |a, _, _| a.workers[USER].refresh())?;
    wait_for(window, cx, "malformed Gmail history", |a| {
        a.status.contains("同步暂停")
    })
    .await?;
    ensure!(db.get("history_id")?.as_deref() == Some("failed"));
    db.set("history_id", "22")?;
    window.update(cx, |a, _, _| a.workers[USER].refresh())?;
    wait_for(window, cx, "retry after interrupted sync", |a| {
        a.status.starts_with("已同步")
    })
    .await?;
    ensure!(db.ids("SELECT COUNT(*) FROM mail", [])? == [2]);

    let mail = db.transaction(|db| {
        db.conn
            .execute("INSERT INTO reminders VALUES('obsolete',1)", [])?;
        db.upsert(&Message {
            uid: "local:snooze".into(),
            thread: "snooze".into(),
            snooze: now() - 1,
            subject: "Wake up".into(),
            labels: vec!["SNOOZED".into()],
            ..Default::default()
        })
    })?;
    wait_for(window, cx, "snooze expired", |_| {
        fs::read_to_string(base().join("qa-notification"))
            .is_ok_and(|id| id == format!("wake-{USER}"))
    })
    .await?;
    ensure!(db.message(mail)?.has(INBOX) && db.message(mail)?.snooze == 0);
    ensure!(db.ids("SELECT ts FROM reminders", [])?.is_empty());

    let broken = db.enqueue("unknown", "invalid", now(), "{}")?;
    wait_for(window, cx, "queue failure", |a| {
        a.banner
            .as_ref()
            .is_some_and(|b| b.bad && b.message.contains("未知的离线任务"))
    })
    .await?;
    window.update(cx, |a, _, _| a.banner = None)?;
    ensure!(
        db.ids(
            "SELECT id FROM work WHERE attempts=1 AND status='pending'",
            []
        )? == [broken]
    );
    db.conn.execute("DELETE FROM work WHERE id=?", [broken])?;
    let ids = db.ids("SELECT id FROM mail WHERE uid='g1'", [])?;
    db.modify(&ids, &Delta::new(&["STARRED"], &[]), true)?;
    wait_for(window, cx, "drain queue after failure", |a| {
        a.db.ids("SELECT id FROM work", [])
            .is_ok_and(|ids| ids.is_empty())
    })
    .await?;
    ensure!(db.message(ids[0])?.has(STAR));
    Ok(())
}
