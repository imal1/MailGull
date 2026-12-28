//! GPUI focus, UTF-16 input, undo and the delivery queue share real editor state.
use super::*;
use workflows::{draw, press, reject};

fn key(window: Handle, shortcut: &'static str, cx: &mut AsyncApp) -> Result<()> {
    let keystroke = Keystroke::parse(shortcut)?;
    AnyWindowHandle::from(window).update(cx, |_, w, cx| w.dispatch_keystroke(keystroke, cx))?;
    draw(window, cx)
}

fn editor(window: Handle, cx: &mut AsyncApp) -> Result<()> {
    press(window, "c", cx)?;
    ensure!(
        window.update(cx, |a, _, _| a.draft.is_some())?,
        "shortcut compose"
    );
    window.update(cx, |a, _, cx| {
        a.set("to", "one@example.test，person", cx);
        a.focus("to");
    })?;
    draw(window, cx)?;
    draw(window, cx)?;
    action(
        window,
        Act::Contact("to", "person0@example.test".into()),
        cx,
    )?;
    ensure!(window.update(cx, |a, _, cx| a.get("to", cx)
        == "one@example.test, person0@example.test")?);
    draw(window, cx)?;
    press(window, "tab", cx)?;
    action(window, Act::ToggleSetting("cc"), cx)?;
    press(window, "shift-tab", cx)?;
    action(window, Act::ToggleSetting("rich"), cx)?;
    action(window, Act::Format("**"), cx)?;
    window.update(cx, |a, _, cx| {
        a.set("body", "甲📬e\u{301}\nsecond line", cx);
        a.focus("body");
    })?;
    draw(window, cx)?;
    window.update(cx, |a, w, cx| {
        a.editors["body"].update(cx, |e, cx| -> Result<()> {
            let mut selection = None;
            ensure!(e.text_for_range(1..3, &mut selection, w, cx).as_deref() == Some("📬"));
            ensure!(selection == Some(1..3));
            ensure!(e.text_length_utf16(w, cx) == Some(e.value.encode_utf16().count()));
            e.set_selected_text_range(1..3, w, cx);
            ensure!(e.selected_text_range(false, w, cx).unwrap().range == (1..3));
            let area = e
                .bounds_for_range(1..3, Bounds::default(), w, cx)
                .context("range bounds")?;
            ensure!(area.size.width >= px(1.) && area.size.height > px(0.));
            ensure!(e.character_index_for_point(area.origin, w, cx).is_some());
            e.replace_and_mark_text_in_range(None, "pinyin", Some(1..3), w, cx);
            ensure!(e.composing() && e.marked_text_range(w, cx) == Some(1..7));
            e.format("__", cx);
            e.suggest(0, "not while marked", cx);
            ensure!(!e.suggesting());
            Ok(())
        })
    })??;
    press(window, "escape", cx)?;
    ensure!(window.update(cx, |a, _, _| a.draft.is_some())?);
    window.update(cx, |a, w, cx| {
        a.editors["body"].update(cx, |e, cx| {
            e.unmark_text(w, cx);
            e.replace_text_in_range(Some(1..7), "📬", w, cx);
            e.set_selected_text_range(5..5, w, cx);
        })
    })?;
    draw(window, cx)?;
    key(window, "backspace", cx)?;
    ensure!(
        window.update(cx, |a, _, cx| a.get("body", cx) == "甲📬\nsecond line")?,
        "backspace split a grapheme"
    );
    key(window, "left", cx)?;
    key(window, "delete", cx)?;
    ensure!(
        window.update(cx, |a, _, cx| a.get("body", cx) == "甲\nsecond line")?,
        "delete split a surrogate pair"
    );
    for shortcut in [
        "cmd-z",
        "cmd-z",
        "cmd-up",
        "shift-right",
        "left",
        "shift-right",
        "right",
        "end",
        "down",
        "up",
        "home",
        "cmd-right",
        "cmd-left",
        "cmd-down",
        "enter",
        "cmd-a",
        "cmd-i",
        "cmd-u",
        "backspace",
        "cmd-z",
    ] {
        key(window, shortcut, cx)?;
    }
    ensure!(window.update(cx, |a, _, cx| a.get("body", cx).contains("second line"))?);
    key(window, "cmd-a", cx)?;
    action(window, Act::Format("~~"), cx)?;
    draw(window, cx)?;
    ensure!(
        window.update(cx, |a, _, cx| a.editors["body"].read(cx).attributes()
            & mailgull::rich::STRIKE
            != 0)?
    );
    window.update(cx, |a, _, cx| {
        a.set("subject", "long subject ".repeat(50), cx);
        a.focus("subject");
    })?;
    draw(window, cx)?;
    key(window, "cmd-right", cx)?;
    key(window, "cmd-left", cx)?;
    window.update(cx, |a, _, _| a.focus("body"))?;
    draw(window, cx)?;
    let position = window.update(cx, |a, w, cx| {
        a.editors["body"].update(cx, |e, cx| {
            e.set("long text\n".repeat(65), cx);
            e.start(cx);
            e.bounds_for_range(0..1, Bounds::default(), w, cx)
                .unwrap()
                .origin
        })
    })?;
    draw(window, cx)?;
    let handle = AnyWindowHandle::from(window);
    handle.update(cx, |_, w, cx| {
        let position = position + point(px(3.), px(5.));
        for count in [1, 2] {
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: count,
                    first_mouse: false,
                    modifiers: Default::default(),
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: position + point(px(20.), px(25.)),
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: count,
                    modifiers: Default::default(),
                }),
                cx,
            );
        }
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(-150.))),
                ..Default::default()
            }),
            cx,
        );
    })?;
    draw(window, cx)?;
    window.update(cx, |a, _, cx| {
        a.set("subject", "editor snapshot", cx);
        a.set("body", "draft body", cx);
        a.edited("body", cx);
    })?;
    action(window, Act::Minimize, cx)?;
    draw(window, cx)?;
    ensure!(window.update(cx, |a, _, _| a.minimized && !a.dirty)?);
    action(window, Act::Restore, cx)?;
    draw(window, cx)?;
    action(window, Act::Toggle(Popup::Schedule), cx)?;
    draw(window, cx)?;
    action(window, Act::Send(true), cx)?;
    let id = window
        .update(cx, |a, _, _| {
            a.queue.first().filter(|q| q.due > now()).map(|q| q.id)
        })?
        .context("scheduled item")?;
    action(window, Act::Screen(Screen::Queue), cx)?;
    draw(window, cx)?;
    action(window, Act::UndoSend(id), cx)?;
    ensure!(
        window.update(cx, |a, _, cx| a.get("body", cx) == "draft body"
            && a.queue.is_empty())?
    );
    action(window, Act::Close, cx)?;
    action(window, Act::Screen(Screen::Drafts), cx)?;
    draw(window, cx)?;
    let id = window
        .update(cx, |a, _, _| {
            a.drafts
                .iter()
                .find(|d| d.subject == "editor snapshot")
                .map(|d| d.id.clone())
        })?
        .context("persisted draft")?;
    action(window, Act::OpenDraft(id), cx)?;
    draw(window, cx)?;
    action(window, Act::Discard, cx)?;
    Ok(())
}

fn queue(window: Handle, cx: &mut AsyncApp) -> Result<()> {
    let (failed, verify, issue) = window.update(cx, |a, _, _| -> Result<_> {
        let mut rows = vec![];
        for state in [
            "verify",
            "failed",
            "running",
            "offline",
            "delivered",
            "pending",
        ] {
            let draft = Draft {
                to: "queue@example.test".into(),
                subject: format!("queued {state}"),
                ..Draft::blank()
            };
            let id = outbox::schedule(&a.db, &draft, ACCOUNT, now() - 5)?;
            a.db.conn.execute(
                "UPDATE work SET status=?1, error='fixture' WHERE id=?2",
                rusqlite::params![state, id],
            )?;
            rows.push(id);
        }
        let issue = a.db.enqueue("labels", "mail-fixture", now(), "{}")?;
        a.db.conn.execute(
            "UPDATE work SET status='failed',error='label issue' WHERE id=?",
            [issue],
        )?;
        let retry = a.db.enqueue("append", "append-fixture", now(), "{}")?;
        a.db.conn.execute(
            "UPDATE work SET status='offline',error='retry' WHERE id=?",
            [retry],
        )?;
        a.settings = a.db.edit_settings(|s| {
            s.mail = Some(mail::Provider::Custom.config(ACCOUNT, mail::Receive::Imap))
        })?;
        Ok((rows[1], rows[0], issue))
    })??;
    action(window, Act::Screen(Screen::Queue), cx)?;
    draw(window, cx)?;
    ensure!(window.update(cx, |a, _, _| a.queue.len() == 6 && a.sync_issues.len() == 2)?);
    reject(window, Act::UndoSend(verify), "无法撤销", cx)?;
    reject(window, Act::Retry(verify), "确认", cx)?;
    reject(window, Act::KeepLocal(issue), "请确认", cx)?;
    action(window, Act::Toggle(Popup::KeepLocal(issue)), cx)?;
    draw(window, cx)?;
    action(window, Act::KeepLocal(issue), cx)?;
    action(window, Act::Retry(failed), cx)?;
    ensure!(window.update(cx, |a, _, _| {
        a.sync_issues.len() == 1
            && a.queue
                .iter()
                .any(|v| v.id == failed && v.status == "pending" && v.error.is_empty())
    })?);
    window.update(cx, |a, _, _| -> Result<()> {
        a.db.conn.execute(
            "DELETE FROM work WHERE kind='send' OR uid='append-fixture'",
            [],
        )?;
        a.settings = a.db.edit_settings(|s| s.mail = None)?;
        Ok(())
    })??;
    action(window, Act::Screen(Screen::Mail), cx)?;
    Ok(())
}

pub(super) async fn run(
    window: Handle,
    rx: &async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    action(window, Act::Nav("in:inbox".into()), cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::Close, cx)?;
    draw(window, cx)?;
    editor(window, cx).context("editor workflow")?;
    ready(window, rx, cx).await?;
    queue(window, cx).context("queue workflow")?;
    Ok(())
}
