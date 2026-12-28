//! Exercise reader state through persisted messages and asynchronous results.
use super::*;
use mailgull::cards::Card;
use workflows::{draw, reject};

fn interactive() -> Message {
    Message {
        uid:"local:interactive".into(), thread:"interactive".into(),ts:now(),
        from:"Sender <sender@example.test>".into(),to:ACCOUNT.into(),
        cc:"team@example.test".into(),bcc:"copy@example.test".into(),
        text:"Summary\n\n> old-message".into(),
        html:"<p>Summary</p><img src='cid:part-0'>".into(),
        amp:r#"<amp-carousel><div>one</div><div>two</div></amp-carousel>
        <form action-xhr="https://example.test/blocked"><input type="checkbox" required name="ok">
        <textarea name="notes"></textarea><select name="day"><option>Monday</option><option>Tuesday</option></select>
        </form><amp-list src="https://example.test/items"></amp-list>"#.into(),
        headers:BTreeMap::from([("list-unsubscribe".into(),"<mailto:leave@example.test>, <https://example.test/leave>".into())]),
        labels:vec!["INBOX".into()],
        parts:(0..8).map(|n| Part{name:format!("part-{n}.txt"), mime:if n==0{"image/png"}else{"text/plain"}.into(),
            cid:if n==0{"part-0".into()}else{String::new()},size:8,data:vec![n;8]}).collect(),
        cards:vec![Card{kind:"活动".into(),key:"event:qa".into(),title:"会议".into(),
            due:Some(now()+86400),..Default::default()}],
        ..Default::default()
    }
}

fn result(window: Handle, task: Assist, text: &str, id: i64, cx: &mut AsyncApp) -> Result<()> {
    window.update(cx, |a, _, cx| {
        a.ai = Answer {
            action: Some(task),
            loading: true,
            ..Default::default()
        };
        a.receive(
            ACCOUNT.into(),
            Event::Completed(
                a.ai_serial.load(Ordering::Acquire),
                task,
                text.into(),
                vec![id],
            ),
            cx,
        );
    })?;
    draw(window, cx)
}

async fn read(window: Handle, rx: &async_channel::Receiver<()>, cx: &mut AsyncApp) -> Result<()> {
    let id = window.update(cx, |app, _, _| app.db.upsert(&interactive()))??;
    action(window, Act::ChooseQuery("old-message".into()), cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::OpenMsg(id), cx)?;
    ready(window, rx, cx).await?;
    let home = mailgull::store::base();
    action(window, Act::ReadHtml(id), cx)?;
    let html = std::fs::read_to_string(home.join("qa-html"))?;
    ensure!(html.contains("Summary") && html.contains("data:image/png;base64,"));
    action(window, Act::File(id, 1, false), cx)?;
    let preview = std::fs::read_to_string(home.join("qa-preview"))?;
    ensure!(std::fs::read(preview)? == [1; 8]);
    let saved = home.join("part-1.txt");
    action(window, Act::File(id, 1, true), cx)?;
    wait_for(window, cx, "cancel save", |a| !a.file_panel_open).await?;
    ensure!(!saved.exists());
    std::fs::write(home.join("qa-allow-save"), b"yes")?;
    action(window, Act::File(id, 1, true), cx)?;
    wait_for(window, cx, "save attachment", |a| !a.file_panel_open).await?;
    ensure!(std::fs::read(saved)? == [1; 8]);
    reject(window, Act::File(id, 100, true), "附件不可用", cx)?;
    let (key, due) = window.update(cx, |a, _, _| -> Result<_> {
        ensure!(
            a.reader.amp.fields.len() == 3,
            "field count {}",
            a.reader.amp.fields.len()
        );
        let m = a.reader.messages.last_mut().context("message")?;
        m.snooze = now() + 3600;
        m.parts[1].size = 2000;
        m.parts[2].size = 2 << 20;
        m.cards.push(Card {
            key: "cancelled".into(),
            canceled: true,
            ..Default::default()
        });
        m.cards.push(Card {
            key: "settled".into(),
            settled: true,
            ..Default::default()
        });
        a.reader.amp.limited = true;
        a.reader.amp.needs_network = true;
        a.reader.amp.slides = vec!["one".into(), "two".into()];
        let c = &m.cards[0];
        Ok((c.key.clone(), c.due.context("reminder timestamp")?))
    })??;
    draw(window, cx)?;
    for op in [
        Act::Quote(id),
        Act::Quote(id),
        Act::ToggleMsg(id),
        Act::ToggleMsg(id),
        Act::Details(id),
        Act::MoreFiles,
        Act::MoreFiles,
        Act::AmpSlide(true),
        Act::AmpSlide(false),
    ] {
        action(window, op, cx)?;
        draw(window, cx)?;
    }
    ensure!(window.update(cx, |a, _, _| !a.show_files
        && a.reader.amp.slide == 0
        && a.reader.expanded.contains(&id))?);
    reject(window, Act::AmpCheck, "必填", cx)?;
    for value in ["yes", "", "yes"] {
        action(window, Act::AmpToggle(0), cx)?;
        ensure!(window.update(cx, |a, _, _| a.reader.amp.fields[0].value == value)?);
    }
    action(window, Act::AmpCheck, cx)?;
    action(window, Act::ManageSubscription(id), cx)?;
    draw(window, cx)?;
    ensure!(window.update(cx, |a, _, _| {
        a.unsubscribe
            .as_ref()
            .is_some_and(|u| u.https == "https://example.test/leave")
    })?);
    action(window, Act::Close, cx)?;
    for enabled in [true, false] {
        action(window, Act::Reminder(key.clone(), due), cx)?;
        draw(window, cx)?;
        ensure!(
            window
                .update(cx, |a, _, _| a
                    .db
                    .ids("SELECT ts FROM reminders WHERE key=?", [&key]))??
                .contains(&due)
                == enabled
        );
    }
    action(window, Act::PreviewCard(key), cx)?;
    ready(window, rx, cx).await?;
    result(window, Assist::Translate, "Translation", id, cx)?;
    action(window, Act::ToggleTranslation, cx)?;
    draw(window, cx)?;
    ensure!(window.update(cx, |a, _, _| a.ai.hidden)?);
    result(window, Assist::Reply, r#"["Yes","No"]"#, id, cx)?;
    ensure!(window.update(cx, |a, _, _| a.ai.replies.len() == 2)?);
    result(window, Assist::Reply, "[]", id, cx)?;
    ensure!(window.update(cx, |a, _, _| a.ai.error)?);
    result(window, Assist::Inbox, "{bad", id, cx)?;
    ensure!(window.update(cx, |a, _, _| a.ai.error)?);
    result(window, Assist::Summary, "no citations", id, cx)?;
    result(window, Assist::Card, "{}", id, cx)?;
    ensure!(window.update(cx, |a, _, _| a.ai.cards.is_empty())?);
    result(
        window,
        Assist::Card,
        r#"{"@type":"ParcelDelivery","trackingNumber":"QA4321","deliveryStatus":"delivered"}"#,
        id,
        cx,
    )?;
    ensure!(window.update(cx, |a, _, _| !a.ai.cards.is_empty())?);
    window.update(cx, |a, _, cx| {
        let serial = a.ai_serial.load(Ordering::Acquire);
        a.receive(ACCOUNT.into(), Event::AiError(serial, "offline".into()), cx);
        ensure!(a.ai.error && !a.ai.loading && a.ai.output == "offline");
        a.receive(
            ACCOUNT.into(),
            Event::Chunk(serial.wrapping_add(1), "stale".into()),
            cx,
        );
        ensure!(a.ai.output == "offline");
        a.ai.loading = true;
        Ok::<_, anyhow::Error>(())
    })??;
    draw(window, cx)?;
    action(window, Act::StopAi, cx)?;
    reject(window, Act::AcceptCard(0), "过期", cx)?;
    action(window, Act::Back, cx)?;
    action(window, Act::Rebuild, cx)?;
    wait_for(window, cx, "index integrity", |a| {
        a.banner
            .as_ref()
            .is_some_and(|b| b.message.contains("已重建"))
    })
    .await?;
    ready(window, rx, cx).await?;
    Ok(())
}

fn events(window: Handle, cx: &mut AsyncApp) -> Result<()> {
    window.update(cx, |a, _, cx| -> Result<()> {
        a.status = "active".into();
        a.receive(
            "other@example.test".into(),
            Event::Error("irrelevant".into()),
            cx,
        );
        ensure!(a.status == "active");
        a.receive(ACCOUNT.into(), Event::Error("offline".into()), cx);
        ensure!(a.status == "offline" && a.banner.take().is_some_and(|b| b.bad));
        a.receive(
            ACCOUNT.into(),
            Event::Imported(mime::ImportStats {
                added: 1,
                duplicates: 2,
                skipped: 3,
            }),
            cx,
        );
        ensure!(a.banner.take().is_some_and(|b| b.bad
            && b.message.contains("2 封重复")
            && b.message.contains("跳过 3")));
        a.settings_to_fields(cx);
        a.db.edit_settings(|s| s.vacation.response_body_plain_text = "from provider".into())?;
        a.receive(ACCOUNT.into(), Event::RemotePreferences, cx);
        ensure!(a.get("vacation", cx) == "from provider");
        a.set("vacation", "unsaved local reply", cx);
        a.db.edit_settings(|s| s.vacation.response_body_plain_text = "newer remote".into())?;
        a.receive(ACCOUNT.into(), Event::RemotePreferences, cx);
        ensure!(
            a.get("vacation", cx) == "unsaved local reply"
                && a.settings.vacation.body() == "newer remote"
        );
        Ok(())
    })?
}

async fn gmail_views(
    window: Handle,
    rx: &async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    // A cached Google draft is usable offline. No sync worker or token exists.
    let id = window.update(cx, |a, _, _| {
        let mut m = interactive();
        m.uid = "draft-version".into();
        m.thread = "draft-thread".into();
        m.subject = "cached draft".into();
        m.labels = vec!["DRAFT".into()];
        m.headers
            .insert("in-reply-to".into(), "<original@example.test>".into());
        m.cards.clear();
        m.parts.truncate(1);
        a.db.upsert(&m)
    })??;
    action(window, Act::OpenMsg(id), cx)?;
    ready(window, rx, cx).await?;
    draw(window, cx)?;
    window.update(cx, |a, _, _| {
        a.directory.active = "cached@example.test".into()
    })?;
    draw(window, cx)?;
    action(window, Act::EditGmail(id), cx)?;
    draw(window, cx)?;
    let draft = window.update(cx, |a, _, _| -> Result<_> {
        let d = a.draft.as_ref().context("draft")?;
        ensure!(
            d.gmail_version == "draft-version"
                && d.thread == "draft-thread"
                && d.files.len() == 1
                && d.in_reply_to == "original@example.test"
        );
        Ok(d.id.clone())
    })??;
    action(window, Act::Screen(Screen::Drafts), cx)?;
    draw(window, cx)?;
    action(window, Act::EditGmail(id), cx)?;
    ensure!(window.update(cx, |a, _, _| {
        a.draft.as_ref().is_some_and(|d| d.id == draft)
    })?);
    window.update(cx, |a, _, cx| {
        a.uploading = Some(draft.clone());
        a.receive(
            a.account().into(),
            Event::DraftResult("other".into(), Err("rejected".into())),
            cx,
        );
        ensure!(a.uploading.as_ref() == Some(&draft) && a.banner.take().is_some_and(|b| b.bad));
        Ok::<_, anyhow::Error>(())
    })??;
    draw(window, cx)?;
    reject(window, Act::Discard, "正在同步", cx)?;
    reject(window, Act::Detach(0), "正在同步", cx)?;
    reject(window, Act::Send(false), "正在同步", cx)?;
    window.update(cx, |a, _, cx| {
        a.receive(
            a.account().into(),
            Event::DraftResult(draft, Ok(("remote-id".into(), "new-version".into()))),
            cx,
        );
        ensure!(
            a.uploading.is_none()
                && a.draft
                    .as_ref()
                    .is_some_and(|d| d.gmail_version == "new-version")
        );
        Ok::<_, anyhow::Error>(())
    })??;
    action(window, Act::UnlinkDraft, cx)?;
    ensure!(window.update(cx, |a, _, _| {
        a.draft
            .as_ref()
            .is_some_and(|d| d.gmail_version.is_empty() && d.gmail_id.is_empty())
    })?);
    action(window, Act::Screen(Screen::Settings), cx)?;
    window.update(cx, |a, _, cx| {
        a.set("vacation", "Offline", cx);
        a.set("vacation_title", "Away", cx);
        a.settings.filters.push(Rule {
            id: "filter".into(),
            query: "is:unread".into(),
            forward: "next@example.test".into(),
            changes: Delta::new(&["STARRED"], &["INBOX"]),
        });
    })?;
    draw(window, cx)?;
    action(window, Act::Toggle(Popup::Rule), cx)?;
    draw(window, cx)?;
    action(window, Act::Close, cx)?;
    action(window, Act::Vacation, cx)?;
    ensure!(window.update(cx, |a, _, _| {
        a.db.settings()
            .is_ok_and(|s| s.vacation.body() == "Offline")
    })?);
    window.update(cx, |a, _, _| a.directory.active = ACCOUNT.into())?;
    action(window, Act::Discard, cx)?;
    ready(window, rx, cx).await?;
    Ok(())
}

pub(super) async fn run(
    window: Handle,
    rx: &async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    read(window, rx, cx).await.context("reader")?;
    events(window, cx).context("event isolation")?;
    ready(window, rx, cx).await?;
    gmail_views(window, rx, cx)
        .await
        .context("cached Gmail drafts")?;
    Ok(())
}
