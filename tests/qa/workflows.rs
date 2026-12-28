//! Interactions in the hidden QA window. All writes go to the test mailbox.
use super::*;

pub(super) fn draw(window: Handle, cx: &mut AsyncApp) -> Result<()> {
    AnyWindowHandle::from(window).update(cx, |_, w, cx| w.draw(cx).clear(cx))
}

pub(super) fn reject(window: Handle, act: Act, expected: &str, cx: &mut AsyncApp) -> Result<()> {
    window.update(cx, |app, w, cx| {
        app.banner = None;
        app.perform(act, w, cx);
        let error = app
            .banner
            .take()
            .context("expected a visible validation error")?;
        ensure!(
            error.bad && error.message.contains(expected),
            "expected {expected}, got {}",
            error.message
        );
        Ok(())
    })?
}

pub(super) fn press(window: Handle, shortcut: &'static str, cx: &mut AsyncApp) -> Result<()> {
    let key = Keystroke::parse(shortcut)?;
    window.update(cx, |app, w, cx| {
        app.keyboard(
            &KeyDownEvent {
                keystroke: key,
                is_held: false,
                prefer_character_input: false,
            },
            w,
            cx,
        )
    })?;
    draw(window, cx)
}

fn popup(window: Handle, kind: Popup, cx: &mut AsyncApp) -> Result<()> {
    action(window, Act::Toggle(kind), cx)?;
    draw(window, cx)?;
    ensure!(window.update(cx, |app, _, _| app.popup == Some(kind))?);
    action(window, Act::Close, cx)?;
    ensure!(window.update(cx, |app, _, _| app.popup.is_none())?);
    Ok(())
}

async fn navigation(
    window: Handle,
    rx: &async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    action(window, Act::Nav("in:inbox".into()), cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::Close, cx)?;
    draw(window, cx)?;
    press(window, "?", cx)?;
    ensure!(window.update(cx, |a, _, _| a.popup == Some(Popup::Help))?);
    press(window, "escape", cx)?;
    press(window, "v", cx)?;
    window.update(cx, |_, w, cx| {
        w.dispatch_action(Box::new(crate::Search), cx)
    })?;
    draw(window, cx)?;
    ensure!(window.update(cx, |a, _, _| a.hints)?);
    for hint in [None, Some(usize::MAX)] {
        window.update(cx, |a, w, cx| {
            a.editors["q"].read(cx).focus.clone().focus(w, cx);
            a.set("q", "is:unread", cx);
            a.hints = true;
            a.hint_idx = hint;
        })?;
        press(window, "enter", cx)?;
        ready(window, rx, cx).await?;
        ensure!(window.update(cx, |a, _, _| a.query == "is:unread" && !a.hints)?);
    }
    action(window, Act::Toggle(Popup::Advanced), cx)?;
    draw(window, cx)?;
    press(window, "enter", cx)?;
    ready(window, rx, cx).await?;
    ensure!(window.update(cx, |a, _, _| a.popup.is_none())?);
    action(window, Act::Nav("in:inbox".into()), cx)?;
    ready(window, rx, cx).await?;
    for toggle in [Act::Collapse, Act::ToggleMore] {
        action(window, toggle.clone(), cx)?;
        draw(window, cx)?;
        action(window, toggle, cx)?;
    }
    for kind in [Popup::Help, Popup::More, Popup::Snooze, Popup::LabelEdit] {
        popup(window, kind, cx)?;
    }
    action(window, Act::SelectPage, cx)?;
    ensure!(window.update(cx, |a, _, _| a.selection.len() == 50)?);
    popup(window, Popup::More, cx)?;
    popup(window, Popup::ApplyLabel, cx)?;
    action(window, Act::ToggleAll, cx)?;
    ensure!(window.update(cx, |a, _, _| a.selection.is_empty())?);
    for (next, offset) in [(true, 50), (false, 0)] {
        action(window, Act::Page(next), cx)?;
        ready(window, rx, cx).await?;
        ensure!(window.update(cx, |a, _, _| a.page.offset == offset)?);
        draw(window, cx)?;
    }
    for category in [1, 2, 3, 4, 0] {
        action(window, Act::Tab(category), cx)?;
        ready(window, rx, cx).await?;
        ensure!(window.update(cx, |a, _, _| a.category == category)?);
        draw(window, cx)?;
    }
    action(window, Act::Refresh, cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::Clear, cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::ChooseQuery("from:".into()), cx)?;
    ensure!(window.update(cx, |a, _, _| a.hints && a.hint_threads().len() <= 3)?);
    action(window, Act::Toggle(Popup::Advanced), cx)?;
    action(window, Act::ResetAdvanced, cx)?;
    for setting in ["has-file", "include-hidden", "smaller"] {
        action(window, Act::ToggleSetting(setting), cx)?;
    }
    window.update(cx, |a, _, cx| {
        a.set("size", "2M", cx);
        a.set("title", "评审", cx);
    })?;
    action(window, Act::RuleFromForm, cx)?;
    draw(window, cx)?;
    ensure!(
        window.update(cx, |a, _, cx| {
            let rule = a.get("rule", cx);
            a.popup == Some(Popup::Rule)
                && rule.contains("评审")
                && rule.contains("has:attachment")
                && rule.contains("smaller:")
        })?,
        "search form lost filters"
    );
    action(window, Act::Close, cx)?;
    action(window, Act::ChooseQuery("person".into()), cx)?;
    ready(window, rx, cx).await?;
    window.update(cx, |a, _, cx| {
        a.set("q", "person", cx);
        a.focus("q");
        a.hints = true;
        ensure!(
            a.hints_for_query().iter().any(|(k, _)| *k == "account"),
            "contact suggestions"
        );
        Ok::<_, anyhow::Error>(())
    })??;
    draw(window, cx)?;
    press(window, "up", cx)?;
    ensure!(window.update(cx, |a, _, _| a.hint_idx.is_some())?);
    press(window, "escape", cx)?;
    action(window, Act::ClearHistory, cx)?;
    ensure!(window.update(cx, |a, _, _| {
        a.db.suggestions("", false).is_ok_and(|v| v.is_empty())
    })?);
    action(window, Act::Nav("in:inbox".into()), cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::Sort, cx)?;
    ready(window, rx, cx).await?;
    ensure!(window.update(cx, |a, _, _| a.sort == Sort::Relevant)?);
    action(window, Act::Sort, cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::Close, cx)?;
    draw(window, cx)?;
    press(window, "j", cx)?;
    press(window, "k", cx)?;
    press(window, "x", cx)?;
    ensure!(window.update(cx, |a, _, _| a.cursor == 0
        && a.selection.contains(&a.page.rows[0].tid))?);
    press(window, "x", cx)?;
    press(window, "s", cx)?;
    ready(window, rx, cx).await?;
    press(window, "o", cx)?;
    ready(window, rx, cx).await?;
    let id = window
        .update(cx, |a, _, _| a.reader.messages.last().map(|m| m.id))?
        .context("keyboard open")?;
    action(window, Act::ShowStars(id), cx)?;
    draw(window, cx)?;
    for color in [7, 7, 0] {
        action(window, Act::Star(id, color), cx)?;
        ready(window, rx, cx).await?;
    }
    ensure!(window.update(cx, |a, _, _| {
        a.db.message(id).is_ok_and(|m| m.has(STAR) && m.star == 0)
    })?);
    press(window, "s", cx)?;
    ready(window, rx, cx).await?;
    for k in ["j", "k"] {
        press(window, k, cx)?;
        ready(window, rx, cx).await?;
    }
    ensure!(window.update(cx, |a, _, _| a.reader.messages.iter().any(|m| m.id == id))?);
    for k in ["r", "a", "f"] {
        press(window, k, cx)?;
        ensure!(
            window.update(cx, |a, _, _| a.draft.is_some())?,
            "keyboard reply {k}"
        );
        action(window, Act::Discard, cx)?;
        ready(window, rx, cx).await?;
        draw(window, cx)?;
    }
    press(window, "u", cx)?;
    ensure!(window.update(cx, |a, _, _| !a.reading())?);
    press(window, "/", cx)?;
    press(window, "escape", cx)?;
    reject(window, Act::OpenHint(-1), "搜索结果", cx)?;
    reject(window, Act::Mark("unknown".into()), "无法识别", cx)?;
    reject(window, Act::MoveTo("missing".into()), "选择", cx)?;
    reject(window, Act::Label("imap-folder:bad".into()), "移动", cx)?;
    Ok(())
}

async fn changes(
    window: Handle,
    rx: &async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    action(window, Act::ChooseQuery("in:anywhere".into()), cx)?;
    ready(window, rx, cx).await?;
    let (tid, id) = window.update(cx, |app, _, _| {
        (app.page.rows[0].tid, app.page.rows[0].star_id)
    })?;
    for (command, flag, present) in [
        ("read", UNREAD, false),
        ("unread", UNREAD, true),
        ("important", IMPORTANT, true),
        ("unimportant", IMPORTANT, false),
        ("star", STAR, true),
        ("archive", INBOX, false),
        ("inbox", INBOX, true),
        ("mute", MUTED, true),
        ("inbox", MUTED, false),
        ("spam", SPAM, true),
        ("trash", TRASH, true),
        ("inbox", TRASH, false),
    ] {
        action(window, Act::Select(tid), cx)?;
        match command {
            "archive" => press(window, "e", cx)?,
            "trash" => press(window, "delete", cx)?,
            _ => action(window, Act::Mark(command.into()), cx)?,
        }
        ready(window, rx, cx).await?;
        ensure!(
            window.update(cx, |a, _, _| a
                .db
                .message(id)
                .is_ok_and(|m| m.has(flag) == present))?,
            "mark {command}"
        );
    }
    for _ in 0..2 {
        action(window, Act::Select(tid), cx)?;
        action(window, Act::Label("local:2".into()), cx)?;
        ready(window, rx, cx).await?;
    }
    action(window, Act::Select(tid), cx)?;
    action(window, Act::Snooze(3600), cx)?;
    ready(window, rx, cx).await?;
    ensure!(window.update(cx, |a, _, _| {
        a.db.message(id).is_ok_and(|m| m.snooze > now())
    })?);
    action(window, Act::Select(tid), cx)?;
    action(window, Act::Mark("inbox".into()), cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::Open(tid), cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::Close, cx)?;
    ensure!(window.update(cx, |a, _, _| !a.reading())?);
    action(window, Act::Open(tid), cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::Mark("important".into()), cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::Toggle(Popup::Snooze), cx)?;
    action(window, Act::Snooze(0), cx)?;
    ready(window, rx, cx).await?;
    ensure!(window.update(cx, |a, _, _| {
        a.db.message(id)
            .is_ok_and(|m| m.snooze > now() && !m.has(INBOX))
    })?);
    action(window, Act::Select(tid), cx)?;
    action(window, Act::Mark("inbox".into()), cx)?;
    ready(window, rx, cx).await?;
    ensure!(window.update(cx, |a, _, _| {
        a.db.message(id)
            .is_ok_and(|m| m.snooze == 0 && m.has(INBOX))
    })?);
    Ok(())
}

fn updates(window: Handle, cx: &mut AsyncApp) -> Result<()> {
    action(window, Act::Screen(Screen::Settings), cx)?;
    reject(window, Act::InstallUpdate, "没有可安装", cx)?;
    window.update(cx, |a, _, cx| a.set("github_token", "wrong\nvalue", cx))?;
    reject(window, Act::CheckUpdate, "格式无效", cx)?;
    let release = update::Release {
        tag: "v1.2.3".into(),
        version: "1.2.3".into(),
        name: "Test".into(),
        notes: "Fixes".into(),
        html_url: "https://example.test/releases".into(),
        published_at: String::new(),
        asset_url: String::new(),
        asset_size: 42,
        asset_sha256: None,
        sums_url: None,
    };
    window.update(cx, |a, _, cx| {
        a.set("github_token", "isolated-token", cx);
        a.set("key", "isolated-key", cx);
        a.set("endpoint", "http://127.0.0.1:12345/v1", cx);
        a.local_confirm = false;
        a.models = vec!["local-model".into(), "other-model".into()];
    })?;
    action(window, Act::SaveConfig, cx)?;
    ensure!(update::has_token() && update::load_token()? == "isolated-token");
    draw(window, cx)?;
    action(window, Act::ForgetGithubToken, cx)?;
    action(window, Act::ForgetKey, cx)?;
    ensure!(!update::has_token());
    for setting in [
        "dense",
        "split",
        "notify",
        "auto-update",
        "away",
        "away-contacts",
        "away-domain",
        "undo",
        "undo",
    ] {
        for _ in 0..2 {
            action(window, Act::ToggleSetting(setting), cx)?;
        }
    }
    window.update(cx, |a, _, _| a.update.checking = true)?;
    window.update(cx, |a, w, cx| {
        a.screen = Screen::Mail;
        w.dispatch_action(Box::new(crate::CheckUpdate), cx);
    })?;
    draw(window, cx)?;
    ensure!(window.update(cx, |a, _, _| a.screen == Screen::Settings
        && a.update.checking)?);
    for result in [
        Err("offline".into()),
        Ok(update::CheckResult::UpToDate {
            latest: "v1".into(),
        }),
        Ok(update::CheckResult::Available(release)),
    ] {
        let failed = result.is_err();
        window.update(cx, |a, _, cx| {
            a.receive(
                "previous-account".into(),
                Event::UpdateChecked {
                    manual: true,
                    result,
                },
                cx,
            );
            ensure!(a.update.error == failed && !a.update.checking);
            a.banner = None;
            Ok::<_, anyhow::Error>(())
        })??;
        draw(window, cx)?;
    }
    if update::current_app_bundle().is_err() {
        reject(window, Act::InstallUpdate, "应用包", cx)?;
    }
    window.update(cx, |a, _, _| a.update.installing = true)?;
    action(window, Act::InstallUpdate, cx)?;
    for (downloaded, total) in [(0, 0), (21, 42), (42, 42)] {
        window.update(cx, |a, _, cx| {
            a.update.installing = true;
            a.receive(
                ACCOUNT.into(),
                Event::UpdateProgress { downloaded, total },
                cx,
            );
            ensure!(a.update.downloaded == downloaded && a.update.total == total);
            Ok::<_, anyhow::Error>(())
        })??;
        draw(window, cx)?;
    }
    window.update(cx, |a, _, cx| {
        a.receive(
            ACCOUNT.into(),
            Event::UpdateInstalled(Err("signature".into())),
            cx,
        );
        ensure!(!a.update.installing && a.update.error && a.update.note == "signature");
        a.banner = None;
        a.update = UpdateState::default();
        Ok::<_, anyhow::Error>(())
    })??;
    action(window, Act::Close, cx)?;
    Ok(())
}

pub(super) async fn exercise(
    window: Handle,
    rx: &async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    navigation(window, rx, cx)
        .await
        .context("mail navigation")?;
    changes(window, rx, cx).await.context("mail flags")?;
    updates(window, cx).context("settings and update states")?;
    ready(window, rx, cx).await?;
    Ok(())
}
