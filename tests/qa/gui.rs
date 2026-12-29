//! Runs against a hidden gpui-fast macOS window. Every screenshot comes
//! directly from that window's Metal scene. No global mouse or keyboard events.
use super::*;
#[path = "accounts.rs"]
mod accounts;
#[path = "cloud.rs"]
mod cloud;
#[path = "composition.rs"]
mod composition;
#[path = "fixture.rs"]
mod fixture;
#[path = "imports.rs"]
mod imports;
#[path = "reader.rs"]
mod reading;
#[path = "workflows.rs"]
mod workflows;
pub(super) const ACCOUNT: &str = fixture::ACCOUNT;

pub(super) fn prepare(dir: &mut Directory) -> Result<()> {
    dir.active = ACCOUNT.into();
    dir.accounts.push(ACCOUNT.into());
    fixture::populate(&Store::open(&account_path(ACCOUNT))?)
}
#[path = "model.rs"]
mod model;
use serde_json::json;

type Handle = WindowHandle<Mailbox>;
static SAVED_FRAMES: AtomicU64 = AtomicU64::new(0);

pub(crate) fn start(window: Task<Result<Handle>>, offscreen: bool, cx: &mut App) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = match window.await {
            Ok(window) => run(window, offscreen, cx).await,
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}

fn render(window: Handle, file: Option<&str>, cx: &mut AsyncApp) -> Result<(u32, u32)> {
    let handle: AnyWindowHandle = window.into();
    handle.update(cx, |_, w, cx| -> Result<_> {
        w.draw(cx).clear(cx);
        let image = w.render_to_image()?;
        let size = image.dimensions();
        if let Some(name) = file {
            ensure!(
                image
                    .as_raw()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .step_by(1231)
                    .any(|rgba| rgba[0] != rgba[1]),
                "empty frame"
            );
            image.save(format!("reports/screens/{name}.png"))?;
            SAVED_FRAMES.fetch_add(1, Ordering::Relaxed);
            eprintln!("rendered {name} {size:?}");
        }
        Ok(size)
    })?
}

fn action(window: Handle, act: Act, cx: &mut AsyncApp) -> Result<()> {
    window.update(cx, |app, w, cx| {
        app.perform(act, w, cx);
        if let Some(b) = &app.banner
            && b.bad
        {
            bail!("UI error: {}", b.message);
        }
        Ok(())
    })?
}
fn click_at(window: Handle, x: f32, y: f32, cx: &mut AsyncApp) -> Result<()> {
    let handle: AnyWindowHandle = window.into();
    let position = point(px(x), px(y));
    handle.update(cx, |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                first_mouse: false,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
    })?;
    handle.update(cx, |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
    })?;
    Ok(())
}
fn drop_path(window: Handle, path: PathBuf, x: f32, y: f32, cx: &mut AsyncApp) -> Result<()> {
    let handle: AnyWindowHandle = window.into();
    let position = point(px(x), px(y));
    let paths = ExternalPaths(std::iter::once(path).collect());
    for event in [
        FileDropEvent::Entered { position, paths },
        FileDropEvent::Pending { position },
        FileDropEvent::Submit { position },
        FileDropEvent::Ended,
    ] {
        handle.update(cx, |_, w, cx| {
            w.dispatch_event(PlatformInput::FileDrop(event), cx);
        })?;
    }
    Ok(())
}
async fn ready(window: Handle, rx: &async_channel::Receiver<()>, cx: &mut AsyncApp) -> Result<()> {
    while window.update(cx, |app, _, _| app.searching)? {
        rx.recv().await?;
    }
    Ok(())
}
async fn wait_for(
    window: Handle,
    cx: &mut AsyncApp,
    label: &str,
    condition: impl Fn(&Mailbox) -> bool,
) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(6);
    while !window.update(cx, |app, _, _| condition(app))? {
        if let Some(reason) = window.update(cx, |app, _, _| {
            app.banner
                .as_ref()
                .filter(|b| b.bad)
                .map(|b| b.message.clone())
        })? {
            bail!("{label}: {reason}");
        }
        if Instant::now() >= end {
            let status = window.update(cx, |app, _, _| {
                (
                    app.status.clone(),
                    app.page.rows.len(),
                    app.queue.len(),
                    app.searching,
                )
            })?;
            bail!("timeout waiting for {label}: {status:?}");
        }
        cx.background_executor()
            .timer(Duration::from_millis(12))
            .await;
    }
    Ok(())
}

async fn list_controls(
    window: Handle,
    rx: &async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    click_at(window, 236., 32., cx)?;
    ensure!(window.update(cx, |app, _, _| app.collapsed)?);
    action(window, Act::ToggleSetting("dense"), cx)?;
    render(window, Some("compact"), cx)?;
    click_at(window, 93., 32., cx)?;
    action(window, Act::ToggleSetting("dense"), cx)?;
    render(window, None, cx)?;
    click_at(window, 256., 127., cx)?;
    ensure!(
        window.update(cx, |app, _, _| app.popup == Some(Popup::Selection))?,
        "selection menu missed"
    );
    render(window, Some("selection-menu"), cx)?;
    click_at(window, 303., 254., cx)?;
    let original = window.update(cx, |app, _, _| {
        ensure!(
            !app.selection.is_empty()
                && app.popup.is_none()
                && app
                    .page
                    .rows
                    .iter()
                    .all(|r| app.selection.contains(&r.tid) == r.has(UNREAD)),
            "unread selection did not match this page"
        );
        Ok::<_, anyhow::Error>(app.selection.clone())
    })??;
    let handle: AnyWindowHandle = window.into();
    render(window, None, cx)?;
    handle.update(cx, |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(1214.), px(281.)),
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
    })?;
    render(window, Some("quick-actions"), cx)?;
    click_at(window, 1214., 281., cx)?;
    ensure!(window.update(cx, |app, _, _| app.popup
        == Some(Popup::RowSnooze(app.page.rows[2].tid)))?);
    action(window, Act::Close, cx)?;
    render(window, None, cx)?;
    for unread in [true, false] {
        // A background search can reset the window's sampled pointer.
        // Enter the row again before clicking the hover-only shortcut.
        handle.update(cx, |_, w, cx| {
            w.simulate_mouse_move(point(px(1186.), px(281.)), cx)
        })?;
        render(window, None, cx)?;
        click_at(window, 1186., 281., cx)?;
        ready(window, rx, cx).await?;
        ensure!(
            window.update(cx, |app, _, _| !app.reading()
                && app.selection == original
                && app.page.rows[2].has(UNREAD) == unread
                && app
                    .page
                    .rows
                    .iter()
                    .filter(|r| original.contains(&r.tid))
                    .all(|r| r.has(UNREAD)))?,
            "row shortcut must act on its own conversation and retain other selections"
        );
        render(window, None, cx)?;
    }
    action(window, Act::SelectMatching(None), cx)
}
async fn narrow_rows(
    window: Handle,
    rx: &async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    action(window, Act::Nav("in:inbox".into()), cx)?;
    ready(window, rx, cx).await?;
    render(window, None, cx)?;
    let last = window.update(cx, |app, _, _| {
        let state = app.scroll.0.borrow();
        let scroll = &state.base_handle;
        for (index, y) in [132., 180., 228., 276., 324., 372., 420.]
            .into_iter()
            .enumerate()
        {
            let row = scroll
                .bounds_for_item(index)
                .context("missing narrow mail row")?;
            ensure!(row.origin.y == px(y), "row {index}: {row:?} expected y={y}");
        }
        Ok::<_, anyhow::Error>(app.page.rows.len() - 1)
    })??;
    let handle = AnyWindowHandle::from(window);
    for _ in 0..last {
        handle.update(cx, |_, w, cx| {
            w.dispatch_keystroke(Keystroke::parse("down").unwrap(), cx)
        })?;
    }
    render(window, None, cx)?;
    render(window, None, cx)?;
    window.update(cx, |app, _, _| {
        let state = app.scroll.0.borrow();
        let scroll = &state.base_handle;
        let row = scroll.bounds_for_item(last).context("missing final row")?;
        ensure!(
            app.cursor == last && app.keyboard_cursor,
            "keyboard cursor {} vs {last}",
            app.cursor
        );
        ensure!(
            scroll.offset().y < px(0.)
                && row.bottom() + scroll.offset().y == scroll.bounds().bottom(),
            "last row {row:?} outside {:?} with offset {:?}",
            scroll.bounds(),
            scroll.offset()
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}

async fn label_actions(
    window: Handle,
    rx: &async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let tid = window.update(cx, |app, _, _| app.page.rows[0].tid)?;
    action(window, Act::Select(tid), cx)?;
    action(window, Act::Toggle(Popup::ApplyLabel), cx)?;
    workflows::draw(window, cx)?;
    action(window, Act::Toggle(Popup::LabelEdit), cx)?;
    window.update(cx, |app, _, cx| app.set("label", "工作/客户评审", cx))?;
    action(window, Act::LabelColor("#653e9b".into()), cx)?;
    render(window, Some("label"), cx)?;
    action(window, Act::SaveLabel, cx)?;
    wait_for(window, cx, "new label", |a| {
        a.folders.iter().any(|(_, n)| n == "工作/客户评审")
    })
    .await?;
    ready(window, rx, cx).await?;
    let id = window.update(cx, |app, _, _| {
        app.folders
            .iter()
            .find(|(_, n)| n == "工作/客户评审")
            .unwrap()
            .0
            .clone()
    })?;
    ensure!(
        window.update(cx, |app, _, _| app
            .page
            .rows
            .iter()
            .any(|r| r.tid == tid && r.labels.contains(&id)))?,
        "label not applied to selection"
    );
    // A check mark in the label sheet is provisional until Apply is clicked.
    for (commit, expected) in [(false, true), (true, false), (true, true)] {
        action(window, Act::SelectMatching(None), cx)?;
        action(window, Act::Select(tid), cx)?;
        action(window, Act::Toggle(Popup::ApplyLabel), cx)?;
        action(window, Act::Label(id.clone()), cx)?;
        ensure!(window.update(cx, |app, _, _| app.popup == Some(Popup::ApplyLabel))?);
        if commit {
            action(window, Act::ApplyLabels, cx)?;
            ready(window, rx, cx).await?;
        } else {
            action(window, Act::Close, cx)?;
        }
        ensure!(window.update(cx, |app, _, _| {
            app.page
                .rows
                .iter()
                .any(|r| r.tid == tid && r.labels.contains(&id) == expected)
        })?);
    }
    action(window, Act::EditLabel(id.clone()), cx)?;
    workflows::draw(window, cx)?;
    window.update(cx, |app, _, cx| app.set("label", "工作/归档", cx))?;
    action(window, Act::SaveLabel, cx)?;
    wait_for(window, cx, "rename", |a| {
        a.folders.iter().any(|(k, n)| k == &id && n == "工作/归档")
    })
    .await?;
    action(window, Act::Toggle(Popup::Rule), cx)?;
    window.update(cx, |app, _, cx| app.set("rule", "subject:评审", cx))?;
    action(window, Act::RuleAction(id.clone(), true), cx)?;
    render(window, Some("filter"), cx)?;
    action(window, Act::SaveRule, cx)?;
    wait_for(window, cx, "rule", |a| !a.settings.filters.is_empty()).await?;
    let rule = window.update(cx, |app, _, _| {
        app.settings.filters.last().unwrap().id.clone()
    })?;
    action(window, Act::Screen(Screen::Settings), cx)?;
    workflows::draw(window, cx)?;
    action(window, Act::Close, cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::ConfirmRemoveRule(rule.clone()), cx)?;
    workflows::draw(window, cx)?;
    action(window, Act::Close, cx)?;
    ensure!(
        window.update(cx, |app, _, _| app
            .settings
            .filters
            .iter()
            .any(|f| f.id == rule))?,
        "cancel removed rule"
    );
    action(window, Act::ConfirmRemoveRule(rule.clone()), cx)?;
    workflows::draw(window, cx)?;
    action(window, Act::RemoveRule(rule), cx)?;
    wait_for(window, cx, "delete rule", |a| a.settings.filters.is_empty()).await?;
    action(window, Act::EditLabel(id.clone()), cx)?;
    workflows::draw(window, cx)?;
    action(window, Act::Toggle(Popup::RemoveLabel), cx)?;
    workflows::draw(window, cx)?;
    action(window, Act::DeleteLabel, cx)?;
    wait_for(window, cx, "delete label", |a| {
        !a.folders.iter().any(|(k, _)| k == &id)
    })
    .await?;
    ready(window, rx, cx).await?;
    ensure!(
        window.update(cx, |app, _, _| app
            .page
            .rows
            .iter()
            .any(|r| r.tid == tid && !r.labels.contains(&id)))?,
        "label removal"
    );
    action(window, Act::Close, cx)?;
    Ok(())
}
async fn run(window: Handle, offscreen: bool, cx: &mut AsyncApp) -> Result<()> {
    if !offscreen && window.update(cx, |app, _, _| app.perf.is_some())? {
        // A hidden GPUI window has no display link. Deliver the frame callbacks
        // ourselves, leaving normal search results and completion logic intact.
        let handle = AnyWindowHandle::from(window);
        while !std::path::Path::new("reports/ui.json").exists() {
            if !window.update(cx, |app, _, _| app.searching)? {
                handle.update(cx, |_, w, cx| {
                    w.draw(cx).clear(cx);
                    w.simulate_next_frame(cx);
                })?;
            }
            cx.background_executor()
                .timer(Duration::from_millis(2))
                .await;
        }
        return Ok(());
    }
    let (tx, rx) = async_channel::bounded(1);
    if let Some(marker) = std::env::var_os("MAILGULL_TRACE_GATE") {
        let marker = PathBuf::from(marker);
        std::fs::write(marker.with_extension("ready"), b"ready")?;
        let start = Instant::now();
        while !marker.is_file() {
            ensure!(
                start.elapsed() < Duration::from_secs(60),
                "trace attachment timed out"
            );
            cx.background_executor()
                .timer(Duration::from_millis(40))
                .await;
        }
    }
    std::fs::create_dir_all("reports/screens")?;
    window.update(cx, |app, _, _| app.signal = Some(tx))?;
    ready(window, &rx, cx).await?;
    if offscreen {
        return bench_ui(window, rx, cx).await;
    }
    window.update(cx, |app, _, _| {
        ensure!(
            app.account() == ACCOUNT && app.page.rows.len() == 50,
            "fixture rows {}",
            app.page.rows.len()
        );
        Ok::<_, anyhow::Error>(())
    })??;
    render(window, Some("inbox"), cx)?;
    list_controls(window, &rx, cx).await?;
    label_actions(window, &rx, cx).await?;
    render(window, None, cx)?;
    click_at(window, 510., 173., cx)?;
    ensure!(
        window.update(cx, |app, _, _| app.reading())?,
        "first message did not open"
    );
    ready(window, &rx, cx).await?;
    render(window, Some("reader"), cx)?;
    action(window, Act::Back, cx)?;
    let (flight, form) = window.update(cx, |app, _, _| {
        (app.page.rows[2].tid, app.page.rows[11].tid)
    })?;
    action(window, Act::Open(flight), cx)?;
    ready(window, &rx, cx).await?;
    render(window, Some("flight"), cx)?;
    action(window, Act::ToggleSplit, cx)?;
    render(window, Some("split"), cx)?;
    action(window, Act::ToggleSplit, cx)?;
    action(window, Act::Open(form), cx)?;
    ready(window, &rx, cx).await?;
    action(window, Act::AmpPanel(0), cx)?;
    action(window, Act::AmpSelect(1), cx)?;
    window.update(cx, |app, _, cx| app.set("amp_0", "林夏", cx))?;
    action(window, Act::AmpCheck, cx)?;
    ensure!(
        window.update(cx, |app, _, _| app.reader.amp.fields[1].value == "周五上午")?,
        "local select did not advance"
    );
    render(window, Some("form"), cx)?;
    window.update(cx, |app, _, cx| {
        let mut messages = app.reader.messages.clone();
        app.set_messages(messages.clone(), cx);
        ensure!(app.get("amp_0", cx) == "林夏", "refresh lost form");
        let m = messages.last_mut().unwrap();
        m.id += 10000;
        m.amp = "<input name=other required>".into();
        app.set_messages(messages, cx);
        ensure!(
            app.get("amp_0", cx).is_empty() && app.reader.panels.is_empty(),
            "stale form"
        );
        Ok::<_, anyhow::Error>(())
    })??;
    action(window, Act::Back, cx)?;
    action(window, Act::ChooseQuery("两个地方".into()), cx)?;
    ready(window, &rx, cx).await?;
    let conversation = window
        .update(cx, |app, _, _| app.page.rows.first().map(|r| r.tid))?
        .context("find earlier mail")?;
    action(window, Act::Open(conversation), cx)?;
    ready(window, &rx, cx).await?;
    let first = window.update(cx, |app, _, _| {
        let first = app.reader.messages.first().unwrap();
        ensure!(
            app.reader.messages.len() == 2
                && app.reader.expanded.contains(&first.id)
                && first.rfc_id == "prev@example.test",
            "open matching letter"
        );
        Ok::<_, anyhow::Error>(first.id)
    })??;
    action(window, Act::Details(first), cx)?;
    render(window, Some("thread"), cx)?;
    action(window, Act::ReplyMessage(first, true, false), cx)?;
    ensure!(
        window.update(cx, |app, _, cx| {
            app.get("to", cx).contains("person3@example.test")
                && app
                    .draft
                    .as_ref()
                    .is_some_and(|d| d.in_reply_to == "prev@example.test")
        })?,
        "reply tied to wrong message"
    );
    action(window, Act::Discard, cx)?;
    action(window, Act::Back, cx)?;
    // Flood the search worker with immediately superseded queries. Only
    // the final generation may be shown or used for a keyboard action.
    window.update(cx, |app, _, cx| {
        for i in 0..64 {
            app.set("q", format!("header:x-project:obsolete-{i}"), cx);
            app.edited("q", cx);
        }
    })?;
    action(window, Act::ChooseQuery("has:attachment 发票".into()), cx)?;
    ready(window, &rx, cx).await?;
    ensure!(
        window.update(cx, |app, _, _| app
            .finish
            .is_some_and(|(g, _)| g == app.generation)
            && app.query == "has:attachment 发票")?,
        "stale result delivered after the final search"
    );
    ensure!(
        window.update(cx, |app, _, _| !app.page.rows.is_empty()
            && app.page.rows.iter().all(|r| r.subject.contains("发票")))?,
        "search did not find invoices"
    );
    render(window, Some("search"), cx)?;
    action(window, Act::Toggle(Popup::Advanced), cx)?;
    render(window, Some("advanced"), cx)?;
    ensure!(
        window.update(cx, |app, _, cx| app.get("contains", cx) == "发票"
            && app.include_attachment)?,
        "advanced search lost current filters"
    );
    action(window, Act::ToggleSetting("advanced-unread"), cx)?;
    ensure!(window.update(cx, |app, _, cx| app.get("contains", cx) == "发票 is:unread")?);
    action(window, Act::ToggleSetting("advanced-unread"), cx)?;
    action(window, Act::ToggleSetting("advanced-more"), cx)?;
    action(window, Act::ToggleSetting("include-hidden"), cx)?;
    window.update(cx, |app, _, cx| app.set("file", "invoice.pdf", cx))?;
    ensure!(window.update(cx, |app, _, cx| app.advanced_more
        && app.include_hidden
        && app.get("file", cx) == "invoice.pdf")?);
    action(window, Act::Close, cx)?;
    action(window, Act::Toggle(Popup::Advanced), cx)?;
    ensure!(window.update(cx, |app, _, cx| !app.advanced_more
        && !app.include_hidden
        && app.get("file", cx).is_empty()
        && app.get("contains", cx) == "发票")?);
    action(window, Act::Advanced, cx)?;
    ready(window, &rx, cx).await?;
    ensure!(
        window.update(cx, |app, _, _| app.page.rows.len() == 5)?,
        "advanced search changed the matches"
    );
    action(window, Act::Chip("has:attachment".into()), cx)?;
    ready(window, &rx, cx).await?;
    ensure!(
        window.update(cx, |app, _, _| app.query == "发票")?,
        "removing chip changed terms"
    );
    action(window, Act::RemoveChip(0), cx)?;
    ready(window, &rx, cx).await?;
    ensure!(window.update(cx, |app, _, _| app.query.is_empty())?);
    action(window, Act::Toggle(Popup::Smart), cx)?;
    render(window, None, cx)?;
    action(
        window,
        Act::SmartQuery(Some("最近一周有附件的未读邮件")),
        cx,
    )?;
    ready(window, &rx, cx).await?;
    ensure!(window.update(cx, |app, _, _| {
        app.popup.is_none()
            && ["newer_than:7d", "has:attachment", "is:unread"]
                .iter()
                .all(|term| app.query.contains(term))
    })?);
    action(window, Act::Toggle(Popup::RuleMatch), cx)?;
    action(window, Act::RuleFromForm, cx)?;
    ensure!(
        window.update(cx, |app, _, cx| app.popup == Some(Popup::Rule)
            && app.get("rule", cx).contains("has:attachment"))?
    );
    action(window, Act::Close, cx)?;
    action(window, Act::Nav("in:inbox".into()), cx)?;
    ready(window, &rx, cx).await?;
    render(window, None, cx)?;
    click_at(window, 106., 84., cx)?;
    ensure!(
        window.update(cx, |app, _, _| app.draft.is_some())?,
        "compose button missed"
    );
    window.update(cx, |app, _, cx| {
        for (k, v) in [
            ("to", "person0@example.test"),
            ("subject", "周五的评审"),
            (
                "body",
                "知夏，你好！\n\n收到，周五的时间没问题。附件里的交互细节我会提前看一下。\n\n祝好",
            ),
        ] {
            app.set(k, v, cx);
            app.edited(k, cx);
        }
    })?;
    window.update(cx, |app, _, _| app.focus("body"))?;
    render(window, None, cx)?;
    let handle: AnyWindowHandle = window.into();
    for (key, formatted) in [
        ("cmd-a", false),
        ("cmd-b", true),
        ("cmd-z", false),
        ("cmd-shift-z", true),
    ] {
        handle.update(cx, |_, w, cx| {
            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx)
        })?;
        ensure!(
            window.update(cx, |app, _, cx| {
                let body = app.editors["body"].read(cx);
                body.styles.valid(&body.value)
                    && (!body.styles.0.is_empty() == formatted)
                    && !body.value.contains('*')
            })?,
            "rich text key {key}"
        );
        render(window, None, cx)?;
    }
    render(window, Some("compose"), cx)?;
    click_at(window, 1210., 738., cx)?;
    ensure!(window.update(cx, |app, _, _| app.popup == Some(Popup::Writing))?);
    render(window, Some("writing-menu"), cx)?;
    action(window, Act::Close, cx)?;
    render(window, None, cx)?;
    click_at(window, 1213., 433., cx)?;
    ensure!(
        window.update(cx, |app, _, cx| app.expanded_draft
            && app.get("subject", cx) == "周五的评审"
            && app.get("body", cx).contains("知夏"))?,
        "expanding composer lost content"
    );
    render(window, Some("compose-large"), cx)?;
    action(window, Act::ResizeDraft, cx)?;
    action(window, Act::SaveDraft, cx)?;
    action(window, Act::ChooseQuery("in:draft 评审".into()), cx)?;
    ready(window, &rx, cx).await?;
    let tid = window.update(cx, |app, _, _| app.page.rows[0].tid)?;
    action(window, Act::Open(tid), cx)?;
    ensure!(
        window.update(cx, |app, _, cx| app.editors["body"].read(cx).styles.at(0)
            == mailgull::rich::BOLD)?,
        "draft lost formatting"
    );
    let current = window.update(cx, |app, w, cx| {
        app.editors["subject"].update(cx, |e, cx| {
            let n = e.value.encode_utf16().count();
            e.replace_and_mark_text_in_range(Some(n..n), "shijian", Some(7..7), w, cx);
            e.replace_text_in_range(None, "时间 📬", w, cx);
        });
        app.draft.as_ref().unwrap().id.clone()
    })?;
    action(window, Act::OpenDraft(current), cx)?;
    ensure!(
        window.update(cx, |app, _, cx| app.get("subject", cx)
            == "周五的评审时间 📬"
            && app.dirty)?,
        "reopening a draft must preserve unflushed input"
    );
    wait_for(window, cx, "automatic draft save", |app| {
        !app.dirty
            && app
                .drafts
                .iter()
                .any(|draft| draft.subject == "周五的评审时间 📬")
    })
    .await?;
    let other = window.update(cx, |app, _, _| -> Result<String> {
        let draft = Draft {
            subject: "草稿列表删除测试".into(),
            ..Draft::blank()
        };
        app.db.save_draft(&draft)?;
        Ok(draft.id)
    })??;
    action(window, Act::Screen(Screen::Drafts), cx)?;
    action(window, Act::ConfirmDiscard(other.clone()), cx)?;
    render(window, None, cx)?;
    action(window, Act::Close, cx)?;
    ensure!(
        window.update(cx, |app, _, _| app.drafts.iter().any(|d| d.id == other))?,
        "cancel deleted the draft"
    );
    action(window, Act::ConfirmDiscard(other.clone()), cx)?;
    action(window, Act::Discard, cx)?;
    ready(window, &rx, cx).await?;
    ensure!(
        window.update(cx, |app, _, cx| app.minimized
            && app.get("subject", cx) == "周五的评审时间 📬"
            && app.draft.as_ref().is_some_and(|d| d.id != other)
            && app
                .db
                .drafts()
                .is_ok_and(|list| !list.iter().any(|d| d.id == other)
                    && list.iter().any(|d| d.subject == "周五的评审时间 📬")))?,
        "discarding a different saved draft changed the minimized editor"
    );
    action(window, Act::Restore, cx)?;
    action(window, Act::SetSchedule(86400), cx)?;
    let id = window.update(cx, |app, _, _| app.queue[0].id)?;
    action(window, Act::UndoSend(id), cx)?;
    ensure!(
        window.update(cx, |app, _, cx| app.get("subject", cx)
            == "周五的评审时间 📬"
            && app.queue.is_empty())?,
        "undo lost draft"
    );
    action(window, Act::Discard, cx)?;
    action(window, Act::Screen(Screen::Settings), cx)?;
    render(window, Some("settings"), cx)?;
    // The 1280×820 floating window places the thumb centers at x=865…1041.
    let slider_x = |level: f32| 865. + 176. * level / 100.;
    click_at(window, slider_x(25.), 338., cx)?;
    ensure!(
        window.update(cx, |app, _, _| app
            .db
            .settings()
            .is_ok_and(|s| s.glass == Some(25)
                && app.settings.glass == s.glass
                && app.glass_drag.is_none()))?,
        "glass level was not saved on release"
    );
    render(window, None, cx)?;
    handle.update(cx, |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("right").unwrap(), cx)
    })?;
    ensure!(
        window.update(cx, |app, _, _| app.settings.glass == Some(26))?,
        "mouse selection should leave the glass slider keyboard-accessible"
    );
    render(window, None, cx)?;
    let target = point(px(slider_x(64.)), px(338.));
    handle.update(cx, |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: point(px(slider_x(26.)), px(338.)),
                button: MouseButton::Left,
                click_count: 1,
                first_mouse: false,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: target,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }),
            cx,
        );
    })?;
    ensure!(
        window.update(cx, |app, _, _| app.glass_drag == Some(64)
            && app.settings.glass == Some(26))?,
        "drag should preview the glass level without saving it"
    );
    handle.update(cx, |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: target,
                button: MouseButton::Left,
                click_count: 1,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
    })?;
    action(window, Act::Screen(Screen::Settings), cx)?;
    ensure!(window.update(cx, |app, _, _| app.settings.glass == Some(64)
        && app.glass_drag.is_none())?);
    action(window, Act::Screen(Screen::Subscriptions), cx)?;
    let id = window.update(cx, |app, _, _| {
        ensure!(
            app.subscriptions.len() == 2 && app.subscriptions[0].count > 1,
            "subscription grouping"
        );
        Ok::<_, anyhow::Error>(app.subscriptions[0].id)
    })??;
    render(window, Some("subscriptions"), cx)?;
    action(window, Act::ManageSubscription(id), cx)?;
    workflows::draw(window, cx)?;
    action(window, Act::Unsubscribe(true), cx)?;
    ensure!(
        window.update(cx, |app, _, cx| app.get("to", cx)
            == "unsubscribe@example.test"
            && app.queue.is_empty())?,
        "unsubscribe must only create a local draft"
    );
    action(window, Act::Discard, cx)?;
    action(window, Act::Screen(Screen::Settings), cx)?;
    model::exercise(window, &rx, cx).await?;
    action(window, Act::ToggleSetting("dark"), cx)?;
    action(window, Act::Nav("in:inbox".into()), cx)?;
    ready(window, &rx, cx).await?;
    render(window, Some("dark"), cx)?;
    action(window, Act::ToggleSetting("dark"), cx)?;
    let last = window.update(cx, |app, _, _| app.page.rows[49].tid)?;
    action(window, Act::Open(last), cx)?;
    ready(window, &rx, cx).await?;
    action(window, Act::Page(true), cx)?;
    ready(window, &rx, cx).await?;
    ensure!(
        window.update(cx, |app, _, _| app.page.offset == 50
            && app.reader.tid == app.page.rows[0].tid)?,
        "next conversation across page boundary"
    );
    action(window, Act::Page(false), cx)?;
    ready(window, &rx, cx).await?;
    ensure!(
        window.update(cx, |app, _, _| app.reader.tid == last
            && app.page.offset == 0)?,
        "previous conversation across page boundary"
    );
    action(window, Act::Back, cx)?;
    window.update(cx, |app, _, cx| {
        app.focus("q");
        app.set("q", "has:a", cx);
        app.edited("q", cx);
    })?;
    ready(window, &rx, cx).await?;
    render(window, None, cx)?;
    handle.update(cx, |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("down").unwrap(), cx)
    })?;
    render(window, Some("suggestions"), cx)?;
    handle.update(cx, |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx)
    })?;
    ready(window, &rx, cx).await?;
    ensure!(
        window.update(cx, |app, _, _| app.query.starts_with("has:attachment")
            && !app.page.rows.is_empty())?,
        "search suggestion selection"
    );
    window.update(cx, |app, _, cx| {
        app.focus("q");
        app.set("q", "发票", cx);
        app.edited("q", cx);
    })?;
    ready(window, &rx, cx).await?;
    render(window, None, cx)?;
    let expected = window.update(cx, |app, _, _| app.hint_threads().last().unwrap().tid)?;
    handle.update(cx, |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("up").unwrap(), cx)
    })?;
    render(window, Some("suggested-threads"), cx)?;
    handle.update(cx, |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx)
    })?;
    ready(window, &rx, cx).await?;
    ensure!(
        window.update(cx, |app, _, _| app.reader.tid == expected
            && !app.hints
            && app.query == "发票")?,
        "opening a matched conversation via keyboard"
    );
    action(window, Act::Back, cx)?;
    handle.update(cx, |_, w, _| w.resize(size(px(880.), px(560.))))?;
    cx.background_executor()
        .timer(Duration::from_millis(80))
        .await;
    narrow_rows(window, &rx, cx).await?;
    action(window, Act::ChooseQuery("has:attachment".into()), cx)?;
    ready(window, &rx, cx).await?;
    ensure!(
        render(window, Some("narrow"), cx)?.0 == 880,
        "new window width"
    );
    click_at(window, 411., 28., cx)?;
    render(window, None, cx)?;
    render(window, Some("narrow-suggestions"), cx)?;
    let (first_result, items) = window.update(cx, |app, w, cx| {
        ensure!(
            app.hints && app.editors["q"].read(cx).focus.is_focused(w),
            "narrow search field focus hints={} focus={}",
            app.hints,
            app.editors["q"].read(cx).focus.is_focused(w)
        );
        Ok::<_, anyhow::Error>((app.hint_threads()[0].tid, app.hints_for_query().len()))
    })??;
    click_at(window, 410., 97. + 30. * items as f32, cx)?;
    ready(window, &rx, cx).await?;
    ensure!(
        window.update(cx, |app, _, _| app.reader.tid == first_result)?,
        "narrow mouse selection"
    );
    action(window, Act::Back, cx)?;
    ready(window, &rx, cx).await?;
    action(window, Act::ToggleAll, cx)?;
    render(window, Some("narrow-selection"), cx)?;
    action(window, Act::ToggleAll, cx)?;
    let tid = window.update(cx, |app, _, _| app.page.rows[0].tid)?;
    action(window, Act::Open(tid), cx)?;
    ready(window, &rx, cx).await?;
    action(window, Act::ToggleSplit, cx)?;
    render(window, Some("narrow-split"), cx)?;
    action(window, Act::Back, cx)?;
    action(window, Act::Toggle(Popup::Advanced), cx)?;
    render(window, Some("narrow-filter"), cx)?;
    action(window, Act::Close, cx)?;
    accounts::narrow(window, cx)?;
    handle.update(cx, |_, w, _| w.resize(size(px(1280.), px(820.))))?;
    cx.background_executor()
        .timer(Duration::from_millis(80))
        .await;
    workflows::exercise(window, &rx, cx).await?;
    composition::run(window, &rx, cx).await?;
    reading::run(window, &rx, cx).await?;
    window.update(cx, |app, _, cx| {
        app.set("key", "dummy-test-key", cx);
        app.include_hidden = true;
        app.filter_changes.add.push("private-label".into());
    })?;
    action(window, Act::Switch(LOCAL.to_string()), cx)?;
    ready(window, &rx, cx).await?;
    ensure!(
        window.update(cx, |app, _, cx| app.page.rows.is_empty()
            && app.get("body", cx).is_empty()
            && app.get("key", cx).is_empty()
            && !app.include_hidden
            && app.filter_changes.add.is_empty())?,
        "account isolation failed"
    );
    render(window, Some("welcome"), cx)?;
    for screen in [
        Screen::Drafts,
        Screen::Queue,
        Screen::Subscriptions,
        Screen::Settings,
        Screen::InboxAI,
    ] {
        action(window, Act::Screen(screen), cx)?;
        workflows::draw(window, cx)?;
    }
    action(window, Act::Close, cx)?;
    action(window, Act::Compose, cx)?;
    workflows::draw(window, cx)?;
    workflows::press(window, "cmd-enter", cx)?;
    ensure!(window.update(cx, |app, _, _| {
        app.banner
            .take()
            .is_some_and(|b| b.bad && b.message.contains("请先连接邮箱"))
    })?);
    ensure!(window.update(cx, |app, _, _| app.queue.is_empty() && app.draft.is_some())?);
    action(window, Act::Discard, cx)?;
    ready(window, &rx, cx).await?;
    accounts::forms(window, cx)?;
    accounts::lifecycle(window, cx).await?;
    ready(window, &rx, cx).await?;
    window.update(cx, |app, w, cx| {
        let aliases = app.settings.aliases.clone();
        app.set("identity", "wrong@example.test", cx);
        app.set("endpoint", "https://example.test/v1", cx);
        app.perform(Act::SaveConfig, w, cx);
        ensure!(app.banner.take().is_some_and(|b| b.bad));
        ensure!(
            app.settings.aliases == aliases && app.db.settings()?.aliases == aliases,
            "rejected setup partially changed settings"
        );
        app.settings_to_fields(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    window.update(cx,|app,w,cx|app.open_urls(vec!["mailto:contact+test@example.test?cc=two@example.test&subject=Hello&attach=file:///tmp/unwanted".into()],w,cx))?;
    ensure!(
        window.update(cx, |app, _, cx| app.get("to", cx)
            == "contact+test@example.test"
            && app.show_cc
            && app.draft.as_ref().unwrap().files.is_empty())?,
        "unsafe mailto"
    );
    render(window, None, cx)?;
    let drop = mailgull::store::base().join("drop.eml");
    std::fs::write(
        &drop,
        "From: qa@example.test\r\nSubject: Sample drop\r\n\r\nHello MailGull",
    )?;
    drop_path(window, drop.clone(), 910., 430., cx)?;
    let snapshot = window.update(cx, |app, _, _| app.draft.as_ref().unwrap().files[0].clone())?;
    ensure!(
        snapshot != drop && std::fs::read(&snapshot)? == std::fs::read(&drop)?,
        "drop must snapshot attachments"
    );
    action(window, Act::Detach(0), cx)?;
    ensure!(
        !snapshot.exists() && drop.exists(),
        "removing a draft copy must keep the source"
    );
    action(window, Act::AddFiles(vec![drop.clone()]), cx)?;
    ensure!(snapshot.is_file(), "reattaching must restore copy");
    action(window, Act::Discard, cx)?;
    ensure!(
        !snapshot.exists() && drop.is_file(),
        "discard leaked a draft copy"
    );
    ready(window, &rx, cx).await?;
    render(window, None, cx)?;
    drop_path(window, drop, 520., 480., cx)?;
    let deadline = Instant::now() + Duration::from_secs(4);
    while window.update(cx, |app, _, _| app.page.rows.is_empty())? {
        ensure!(Instant::now() < deadline, "drop to import");
        cx.background_executor()
            .timer(Duration::from_millis(15))
            .await;
    }
    ensure!(
        window.update(cx, |app, _, _| app.page.rows.len() == 1
            && app.page.rows[0].subject == "Sample drop"
            && app.queue.is_empty())?,
        "mail drop import"
    );
    cloud::run(window, &rx, cx)
        .await
        .context("offline provider workflows")?;
    imports::run(window, &rx, cx)
        .await
        .context("local file import")?;
    std::fs::write(
        "reports/visual.json",
        serde_json::to_vec_pretty(
            &json!({"status":"passed","renderer":"gpui-fast Metal render_to_image","mode":"hidden test window","screens":SAVED_FRAMES.load(Ordering::Relaxed),"model":"scripted loopback fixture"}),
        )?,
    )?;
    Ok(())
}

async fn bench_ui(
    window: Handle,
    rx: async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let first = window
        .update(cx, |app, _, _| app.finish.take())?
        .context("missing initial frame")?;
    let viewport = render(window, None, cx)?;
    let startup = first.1.elapsed().as_secs_f64() * 1000.;
    let process_startup = crate::elapsed_ms();
    native::trace(first.0, false);
    let mut values = vec![];
    let mut matched_ms = vec![];
    let mut paint_ms = vec![];
    let diverse = std::env::var_os("MAILGULL_VARIETY").is_some();
    let input = std::env::var("MAILGULL_VARIETY").is_ok_and(|v| v == "edited");
    if input {
        window.update(cx, |app, w, cx| {
            app.editors["q"].read(cx).focus.clone().focus(w, cx)
        })?;
        render(window, None, cx)?;
    }
    let queries = if diverse {
        (0..300)
            .map(|i| match i % 10 {
                0 => format!("from:member{}@example.test", i),
                1 => format!("team{} is:unread", i % 137),
                2 => format!("to:mailgull@example.test from:member{}", i + 50),
                3 => format!("{{from:member{} from:member{}}} -is:starred", i + 1, i + 2),
                4 => format!("team{} \"project delivery\"", i % 137),
                5 => format!("team{} 付款", i % 137),
                6 => format!("header:X-Project:team-{:03}", i % 137),
                7 => format!("list:team{}@example.test larger:{}", i % 40, 1250 + i),
                8 => format!("label:项目/团队{} -is:starred smaller:{}", i % 40, 9600 - i),
                _ => format!("deliveredto:me team{} has:attachment", i % 137),
            })
            .collect::<Vec<_>>()
    } else {
        bench::CASES.map(String::from).to_vec()
    };
    let rounds = if diverse {
        queries.len()
    } else {
        queries.len() + 300
    };
    for i in 0..rounds {
        let query = &queries[i % queries.len()];
        let editing_started = Instant::now();
        window.update(cx, |app, w, cx| {
            app.sort = if i % 2 == 0 {
                Sort::Recent
            } else {
                Sort::Relevant
            };
            if input {
                app.editors["q"].update(cx, |e, cx| {
                    let n = e.value.encode_utf16().count();
                    e.replace_text_in_range(Some(0..n), query, w, cx);
                });
            } else {
                app.query = query.clone();
                app.set("q", &app.query, cx);
                app.submit(0);
            }
        })?;
        ready(window, &rx, cx).await?;
        if input {
            ensure!(
                window.update(cx, |app, w, cx| app.query == *query
                    && app.hints
                    && app.editors["q"].read(cx).focus.is_focused(w))?,
                "editor did not submit query"
            );
        }
        let (start, len) =
            window.update(cx, |app, _, _| (app.finish.take(), app.page.rows.len()))?;
        let (generation, start) = start.context("no query completion")?;
        let start = if input { editing_started } else { start };
        ensure!(
            len == 50,
            "query {} produced {len} rows",
            queries[i % queries.len()]
        );
        let matched = start.elapsed().as_secs_f64() * 1000.;
        render(window, None, cx)?;
        let frame = start.elapsed().as_secs_f64() * 1000.;
        matched_ms.push(matched);
        paint_ms.push(frame - matched);
        values.push(frame);
        native::trace(generation, false);
    }
    let count = window.update(cx, |app, _, _| app.db.ids("SELECT count(*) FROM mail", []))??[0];
    let protocol = window.update(cx, |app, _, _| {
        app.settings.mail.as_ref().map(|c| {
            (
                c.receive.name(),
                app.account() == app.settings.account,
                app.workers.is_empty(),
            )
        })
    })?;
    if diverse {
        ensure!(
            queries.iter().collect::<BTreeSet<_>>().len() == queries.len(),
            "duplicate queries"
        );
        let (name, scope) = if input {
            (
                "reports/gpu-input.json",
                "300 distinct queries from text replacement through suggestions, Metal rendering and readback",
            )
        } else {
            (
                "reports/gpu-varied.json",
                "300 distinct queries through Metal render and readback in one new process",
            )
        };
        let report = json!({"protocol":protocol,"records":count,"page":50,"unit":"ms","viewport":viewport,"stats":bench::Perf::stats(&values),"samples":values,"queries":queries,"match_ms":matched_ms,"paint_readback_ms":paint_ms,"scope":scope});
        std::fs::write(name, serde_json::to_vec_pretty(&report)?)?;
        println!("{}", report["stats"]);
        return Ok(());
    }
    let (first, warm) = values.split_at(queries.len());
    let report = json!({"records":count,"page":50,"initial_frame_ms":startup,"process_to_frame_ms":process_startup,"unit":"ms","viewport":viewport,"first":bench::Perf::stats(first),"warm":bench::Perf::stats(warm),"samples":warm,"first_samples":first,"queries":queries,"match_ms":matched_ms,"paint_readback_ms":paint_ms,"scope":"submit to GPU render and CPU readback of a hidden gpui-fast Metal window. Excludes physical screen presentation."});
    std::fs::write(
        "reports/gpu-offscreen.json",
        serde_json::to_vec_pretty(&report)?,
    )?;
    println!("{}", report["warm"]);
    Ok(())
}
