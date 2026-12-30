//! GPUI test platform, in-memory SQLite and a non-networked mailbox.
use super::*;

fn startup() -> Startup {
    Startup {
        dir: Directory {
            active: LOCAL.into(),
            accounts: vec![LOCAL.into()],
            ..Directory::default()
        },
        db: Store::memory().unwrap(),
        db_path: ":memory:".into(),
        settings: Settings::with_account(LOCAL),
        perf: true,
        auto_update: false,
    }
}

#[::core::prelude::v1::test]
fn clipboard_actions_are_explicit_and_suggestions_require_the_original_mail() -> Result<()> {
    let mut context = TestAppContext::single();
    let view = context.add_window(|w, cx| Mailbox::new(w, cx, startup()));
    view.update(&mut context, |a, w, cx| {
        a.ai.output = "local answer".into();
        a.perform(Act::CopyAi, w, cx);
        a.ai.action = Some(Assist::Card);
        a.ai.sources = vec![1234];
        a.perform(Act::AcceptCard(0), w, cx);
        assert!(
            a.banner
                .take()
                .is_some_and(|b| b.bad && b.message.contains("原邮件"))
        );
        a.set_messages(Vec::new(), cx);
        assert!(!a.reading());
        a.ai = Answer::default();
        let _ = a.answer(cx);
        let _ = a.compose_view(w, cx);
        let _ = a.reader_view(cx);
    })?;
    assert_eq!(
        context.read_from_clipboard().unwrap().text().as_deref(),
        Some("local answer")
    );
    view.update(&mut context, |a, w, cx| {
        a.popup = Some(Popup::Unsubscribe);
        a.unsubscribe = Some(mime::Unsubscribe::parse("<https://example.test/leave>").unwrap());
        a.perform(Act::Unsubscribe(false), w, cx);
        assert!(a.popup.is_none() && a.draft.is_none());
        a.unsubscribe = Some(mime::Unsubscribe::parse("<mailto:list@example.test>").unwrap());
        a.perform(Act::Unsubscribe(false), w, cx);
        assert!(a.banner.take().is_some_and(|b| b.bad));
    })?;
    assert_eq!(
        context.read_from_clipboard().unwrap().text().as_deref(),
        Some("https://example.test/leave")
    );
    context.quit();
    Ok(())
}

#[::core::prelude::v1::test]
fn resource_lookup_and_theme_highlights_handle_missing_or_overlapping_items() -> Result<()> {
    let source = crate::icons::Icons;
    assert!(source.list("private")?.is_empty());
    assert!(source.load("not-found")?.is_none());
    assert!(std::str::from_utf8(&source.load("globe")?.unwrap())?.contains("<svg"));
    assert!(time_label(i64::MAX, true).is_empty());
    assert!(time_label(1, false).contains('/'));
    let mut context = TestAppContext::single();
    let view = context.add_window(|w, cx| Mailbox::new(w, cx, startup()));
    view.update(&mut context, |a, w, cx| {
        a.settings.dark = true;
        let p = a.palette();
        let _ = highlight("Abc Abc", &["abc".into(), "ab".into()], p);
        let _ = tool("restore", "inbox", Act::Mark("inbox".into()), p, cx);
        let _ = tool("preview", "eye", Act::PreviewFile(0), p, cx);
        let _ = tooltip("This is a hint")(w, cx);
    })?;
    context.quit();
    Ok(())
}

fn with_mailbox(
    check: impl FnOnce(&mut Mailbox, &mut Window, &mut Context<Mailbox>) -> Result<()>,
) -> Result<()> {
    let mut context = TestAppContext::single();
    let view = context.add_window(|w, cx| Mailbox::new(w, cx, startup()));
    view.update(&mut context, check)??;
    context.quit();
    Ok(())
}

#[::core::prelude::v1::test]
fn vanished_folders_and_threads_recover_without_showing_stale_search_results() -> Result<()> {
    with_mailbox(|a, _, cx| {
        a.folder = r#"label:"removed""#.into();
        a.refresh_lists()?;
        assert_eq!(a.folder, "in:inbox");
        let result = |generation, result| Event::Search {
            generation,
            result,
            start: Instant::now(),
        };
        let first = a.generation;
        a.receive(
            LOCAL.into(),
            result(
                first,
                Ok(Page {
                    offset: 100,
                    total: 49,
                    ..Default::default()
                }),
            ),
            cx,
        );
        assert!(a.generation > first && a.searching);
        a.receive(LOCAL.into(), result(first, Err("old request".into())), cx);
        assert!(a.banner.is_none() && a.searching);
        a.open_after = Some((a.generation, true));
        let page = Page {
            rows: vec![Summary {
                tid: 12,
                ..Default::default()
            }],
            ..Default::default()
        };
        a.receive(LOCAL.into(), result(a.generation, Ok(page)), cx);
        assert!(
            a.banner
                .take()
                .is_some_and(|b| b.bad && b.message.contains("会话已移除"))
        );
        a.receive(
            LOCAL.into(),
            result(a.generation, Err("no results".into())),
            cx,
        );
        assert!(a.page.rows.is_empty() && !a.searching);
        assert!(
            a.banner
                .take()
                .is_some_and(|b| b.bad && b.message == "no results")
        );
        a.receive(
            LOCAL.into(),
            Event::Connected("demo@mailgull.test".into()),
            cx,
        );
        assert!(
            a.banner
                .take()
                .is_some_and(|b| b.bad && b.message.contains("已停用"))
        );
        assert_eq!(a.account(), LOCAL);
        a.db.conn.execute_batch("DROP TABLE label_defs")?;
        for event in [
            Event::RemotePreferences,
            Event::Preferences("changed".into()),
        ] {
            a.receive(LOCAL.into(), event, cx);
            assert!(
                a.banner
                    .take()
                    .is_some_and(|b| b.bad && b.message.contains("label_defs"))
            );
        }
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn local_search_works_without_a_model_and_rejects_missing_or_stale_sources() -> Result<()> {
    with_mailbox(|a, w, cx| {
        a.set("q", "PDF附件", cx);
        a.ask(Assist::Interpret, cx)?;
        assert!(a.query.contains("filename:pdf") && !a.ai.loading);
        assert!(a.banner.take().is_some_and(|b| !b.bad));
        assert!(a.ask(Assist::Summary, cx).is_err());
        a.local_confirm = true;
        a.set("model", "   ", cx);
        a.perform(Act::SaveConfig, w, cx);
        assert!(
            a.banner
                .take()
                .is_some_and(|b| b.bad && b.message.contains("模型名称"))
        );
        a.set("model", "group/cheap-first", cx);
        a.perform(Act::SaveConfig, w, cx);
        assert!(a.settings.model_local_confirmed && a.settings.model == "group/cheap-first");
        a.banner = None;
        a.edited("endpoint", cx);
        assert!(!a.local_confirm);
        a.settings.model_local_confirmed = true;
        assert!(a.ask(Assist::Summary, cx).is_err());
        a.perform(Act::AskMessage(Assist::Summary, 1), w, cx);
        assert!(
            a.banner
                .take()
                .is_some_and(|b| b.bad && b.message.contains("已更改"))
        );
        let old = a.query.clone();
        a.complete_ai(Assist::Interpret, "( OR )".into(), vec![], cx);
        assert!(a.banner.take().is_some_and(|b| b.bad));
        assert_eq!(a.query, old);
        a.ai.action = Some(Assist::Inbox);
        a.ai.loading = true;
        let _ = a.inbox_ai(cx);
        a.ai.loading = false;
        let _ = a.inbox_ai(cx);
        a.complete_ai(
            Assist::Inbox,
            r#"[{"kind":"todo","priority":2,"source":1,"title":"Follow up","detail":"Call today"}]"#.into(),
            vec![1],
            cx,
        );
        assert!(!a.ai.error && a.ai.items.len() == 1);
        assert!(a.ai.items[0].todo && a.ai.items[0].id == 1);
        let _ = a.inbox_ai(cx);
        a.perform(Act::Done(1), w, cx);
        assert!(a.done.contains(&1));
        let _ = a.inbox_ai(cx);
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn opening_links_respects_modal_account_setup_and_preserves_existing_edits() -> Result<()> {
    with_mailbox(|a, w, cx| {
        a.perform(Act::Server(account::Action::New), w, cx);
        a.perform(Act::Compose, w, cx);
        assert!(a.popup == Some(Popup::Server) && a.draft.is_none());
        a.open_urls(vec!["unknown://local/path".into()], w, cx);
        assert!(a.popup.is_none() && a.banner.take().is_some_and(|b| b.bad));
        a.settings.signature = "Regards".into();
        a.perform(Act::Compose, w, cx);
        assert_eq!(a.get("body", cx), "\n\nRegards");
        a.ai.action = Some(Assist::Polish);
        a.ai.output = "replacement".into();
        let _ = a.answer(cx);
        a.editors["body"].update(cx, |e, cx| e.suggest(0, "candidate", cx));
        assert!(a.editors["body"].read(cx).suggesting());
        a.edited("body", cx);
        assert!(!a.editors["body"].read(cx).suggesting() && a.ai.action.is_none());
        a.set("subject", "existing draft", cx);
        a.edited("subject", cx);
        a.open_urls(vec!["mailto:one@example.test?body=Hello".into()], w, cx);
        assert_eq!(a.get("body", cx), "Hello\n\nRegards");
        assert_eq!(a.db.drafts()?[0].subject, "existing draft");
        a.set("subject", "second draft", cx);
        a.edited("subject", cx);
        a.receive(LOCAL.into(), Event::UpdateInstalled(Ok("v2".into())), cx);
        assert!(!a.dirty && a.db.drafts()?.len() == 2);
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn imap_labels_do_not_mix_with_local_drafts_and_custom_labels() -> Result<()> {
    with_mailbox(|a, _, cx| {
        a.directory.active = "imap@example.test".into();
        a.settings.mail = Some(mail::Config {
            receive: mail::Receive::Imap,
            ..Default::default()
        });
        a.screen = Screen::Drafts;
        a.drafts.push(Draft::blank());
        let _ = a.saved(cx);
        a.reader.tid = 1;
        a.reader.messages.push(Message {
            id: 1,
            uid: "local:draft:1".into(),
            labels: vec!["DRAFT".into(), "work".into()],
            ..Default::default()
        });
        a.reader.expanded.insert(1);
        let _ = a.reader_view(cx);
        a.folders.push(("imap-folder:1".into(), "Archive".into()));
        let _ = a.overlay(Popup::ApplyLabel, cx);
        a.folders.push(("work".into(), "Work".into()));
        let _ = a.overlay(Popup::ApplyLabel, cx);
        a.destinations.push(("Archive".into(), "Archive".into()));
        let _ = a.overlay(Popup::More, cx);
        assert!(a.reader.messages[0].has(DRAFT));
        assert_eq!(a.reader.messages[0].labels, ["DRAFT", "work"]);
        Ok(())
    })
}

struct HintHost;
impl Render for HintHost {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().child(tooltip("Preview attachment")(w, cx))
    }
}

#[::core::prelude::v1::test]
fn tooltip_renders_in_the_test_window() -> Result<()> {
    let mut context = TestAppContext::single();
    let window = context.add_window(|_, _| HintHost);
    AnyWindowHandle::from(window).update(&mut context, |_, w, cx| w.draw(cx).clear(cx))?;
    context.quit();
    Ok(())
}

fn check_menu_bar(home: &std::path::Path) -> Result<()> {
    unsafe extern "C" {
        fn qa_menu_choose(tag: i32) -> bool;
    }
    let unavailable = home.join("qa-menu-unavailable");
    std::fs::write(&unavailable, [])?;
    let mut context = TestAppContext::single();
    let view = context.add_window(|w, cx| {
        let mut app = Mailbox::new(w, cx, startup());
        app.perf = None;
        app.directory.icons = IconLocation::MenuBar;
        app.install_menu_bar(w, cx);
        assert!(app.menu_bar.is_none() && app.directory.icons == IconLocation::Dock);
        assert!(app.banner.take().is_some_and(|b| b.bad));
        let _ = app.preferences(cx);
        app
    });
    std::fs::remove_file(unavailable)?;
    let choose = |tag, cx: &mut TestAppContext| {
        assert!(unsafe { qa_menu_choose(tag) });
        cx.run_until_parked();
    };
    let title = || std::fs::read_to_string(home.join("qa-menu-title")).unwrap();
    view.update(&mut context, |a, w, cx| {
        a.perform(Act::IconLocation(IconLocation::Both), w, cx);
        assert!(a.menu_bar.is_some() && title().is_empty());
        a.unread = 5;
        a.perform(Act::ToggleSetting("menu-status"), w, cx);
        assert_eq!(title(), "5");
        a.perform(Act::IconLocation(IconLocation::MenuBar), w, cx);
        assert!(a.menu_bar.is_some());
    })?;
    assert!(Startup::load()?.menu_only() && Directory::load()?.menu_status);
    view.update(&mut context, |a, _, cx| -> Result<()> {
        // Use a local worker so a simulated second mailbox never attempts a login.
        let other = "second@example.test";
        a.workers
            .insert(other.into(), Jobs::start(LOCAL.into(), a.tx.clone()));
        let failed = |retrying| Event::SyncFailed {
            reason: "private diagnostic".into(),
            retrying,
        };
        a.receive(other.into(), failed(true), cx);
        assert_eq!(title(), "5");
        a.directory.active = other.into();
        a.update_menu_bar();
        assert_eq!(title(), "5 !");
        a.receive(other.into(), Event::Syncing, cx);
        assert_eq!(title(), "5 ↻");
        a.receive(other.into(), failed(false), cx);
        assert_eq!(title(), "5 !");
        a.receive(other.into(), Event::Synced(0), cx);
        assert!(title().is_empty());
        a.directory.active = LOCAL.into();
        a.workers.remove(other);
        a.db.conn.execute(
            "INSERT INTO work(kind,uid,due,status,data) VALUES('send','test',0,'verify',?)",
            [r#"{"draft":{"subject":"private","to":"private"}}"#],
        )?;
        a.refresh_lists()?;
        assert_eq!(title(), "!");
        a.db.conn.execute("DELETE FROM work WHERE uid='test'", [])?;
        a.refresh_lists()?;
        assert!(title().is_empty());
        Ok(())
    })??;
    choose(2, &mut context);
    view.update(&mut context, |a, _, cx| {
        a.set("body", "keep this draft", cx);
        a.edited("body", cx);
    })?;
    choose(1, &mut context);
    choose(3, &mut context);
    view.update(&mut context, |a, _, _| assert!(a.dirty && !a.minimized))?;
    choose(5, &mut context);
    view.update(&mut context, |a, _, _| {
        assert!(a.screen == Screen::Settings && a.preference == Preference::Appearance);
        assert!(a.minimized && !a.dirty);
        assert_eq!(a.db.drafts().unwrap()[0].body, "keep this draft");
    })?;
    choose(2, &mut context);
    choose(5, &mut context);
    view.update(&mut context, |a, _, _| assert!(a.minimized))?;
    choose(4, &mut context);
    view.update(&mut context, |a, w, cx| {
        assert!(a.screen == Screen::Queue);
        a.perform(Act::Server(account::Action::New), w, cx);
    })?;
    choose(2, &mut context);
    view.update(&mut context, |a, w, cx| {
        assert!(a.popup == Some(Popup::Server) && a.minimized);
        a.perform(Act::Close, w, cx);
        a.perform(Act::IconLocation(IconLocation::Dock), w, cx);
        assert!(a.menu_bar.is_none() && !unsafe { qa_menu_choose(2) });
        a.perform(Act::IconLocation(IconLocation::Both), w, cx);
        assert!(a.menu_bar.is_some() && a.directory.menu_status);
    })?;
    choose(6, &mut context);
    context.quit();
    Ok(())
}

#[::core::prelude::v1::test]
fn failed_autosave_blocks_close_until_the_draft_is_durable() -> Result<()> {
    let mut context = TestAppContext::single();
    let timer = context.executor();
    let (view, test) = context.add_window_view(|w, cx| {
        let mut app = Mailbox::new(w, cx, startup());
        app.signal = Some(async_channel::unbounded().0);
        app
    });
    test.update(|w, cx| {
        view.update(cx, |a, cx| {
            a.db.conn.execute_batch(
                "CREATE TRIGGER reject_draft BEFORE INSERT ON drafts
          BEGIN SELECT RAISE(ABORT, 'write denied'); END",
            )?;
            a.perform(Act::Compose, w, cx);
            a.set("body", "important memo", cx);
            a.edited("body", cx);
            Ok::<_, anyhow::Error>(())
        })
    })?;
    test.run_until_parked();
    timer.advance_clock(Duration::from_millis(360));
    test.run_until_parked();
    test.update(|_, cx| {
        view.update(cx, |a, _| {
            assert!(a.dirty && a.db.drafts().unwrap().is_empty());
            assert!(
                a.banner
                    .take()
                    .is_some_and(|b| b.bad && b.message.contains("write denied"))
            );
        })
    });
    assert!(!test.simulate_close());
    test.update(|_, cx| {
        view.update(cx, |a, _| {
            assert!(a.banner.as_ref().is_some_and(|b| b.bad));
            a.db.conn
                .execute_batch("DROP TRIGGER reject_draft")
                .unwrap();
        })
    });
    assert!(test.simulate_close());
    test.run_until_parked();
    timer.advance_clock(Duration::from_secs(8));
    test.run_until_parked();
    test.update(|_, cx| {
        view.update(cx, |a, _| {
            assert!(!a.dirty && a.banner.is_none());
            assert_eq!(a.db.drafts().unwrap()[0].body, "important memo");
        })
    });
    context.quit();
    Ok(())
}

#[::core::prelude::v1::test]
fn focus_changes_hide_search_hints_and_server_setup_ignores_menu_actions() -> Result<()> {
    let mut context = TestAppContext::single();
    let (view, test) = context.add_window_view(|w, cx| {
        let mut app = Mailbox::new(w, cx, startup());
        app.signal = Some(async_channel::unbounded().0);
        app
    });
    test.update(|w, cx| {
        w.activate_window();
        w.draw(cx).clear(cx);
    });
    test.run_until_parked();
    test.update(|w, cx| {
        view.update(cx, |a, cx| {
            a.hints = false;
            a.hint_idx = Some(2);
            a.editors["q"].read(cx).focus.clone().focus(w, cx);
        })
    });
    test.update(|w, cx| w.draw(cx).clear(cx));
    test.run_until_parked();
    test.update(|w, cx| {
        view.update(cx, |a, cx| {
            assert!(a.hints && a.hint_idx.is_none());
            a.root.focus(w, cx);
        })
    });
    test.update(|w, cx| w.draw(cx).clear(cx));
    test.run_until_parked();
    test.update(|w, cx| {
        view.update(cx, |a, cx| {
            assert!(!a.hints);
            a.perform(Act::Server(account::Action::New), w, cx);
            a.edited("mx_unknown", cx);
        })
    });
    test.dispatch_action(crate::Search);
    test.update(|w, cx| {
        view.update(cx, |a, cx| {
            assert!(a.popup == Some(Popup::Server) && !a.hints);
            a.perform(Act::Close, w, cx);
            a.directory.active = "person@gmail.com".into();
            a.settings.mail = Some(mail::Provider::Google.config(a.account(), mail::Receive::Imap));
            a.perform(Act::Server(account::Action::Edit), w, cx);
            assert!(a.server.editing);
            a.directory.active = LOCAL.into();
            a.perform(Act::Server(account::Action::Submit), w, cx);
            assert!(
                a.server
                    .result
                    .as_ref()
                    .is_some_and(|(bad, text)| *bad && text.contains("账号已更改"))
            );
        })
    });
    context.quit();
    Ok(())
}

#[::core::prelude::v1::test]
fn file_panel_ignores_late_results_after_switch_and_allows_a_retry() -> Result<()> {
    let mut cx = TestAppContext::single();
    let window = cx.add_window(|w, cx| Mailbox::new(w, cx, startup()));
    let (tx, rx) = async_channel::bounded(1);
    window.update(&mut cx, |app, w, cx| {
        app.file_panel(
            w,
            cx,
            async move { rx.recv().await.unwrap() },
            |_, _, _, _| panic!("a selection leaked into the new account"),
        );
        app.file_panel(
            w,
            cx,
            async { panic!("opened a second panel") },
            |_, _: (), _, _| Ok(()),
        );
        app.directory.active = "another@example.test".into();
    })?;
    cx.run_until_parked();
    tx.try_send(())?;
    cx.run_until_parked();
    window.update(&mut cx, |app, w, cx| {
        assert!(!app.file_panel_open);
        app.file_panel(w, cx, async { "retried" }, |app, value, _, _| {
            app.status = value.into();
            Ok(())
        });
    })?;
    cx.run_until_parked();
    window.update(&mut cx, |app, _, _| {
        assert_eq!(app.status, "retried");
        assert!(!app.file_panel_open);
    })?;
    cx.quit();
    Ok(())
}

#[::core::prelude::v1::test]
fn isolated_startup_and_denied_system_operations() -> Result<()> {
    use std::fs;
    // Separate the platform's simulated locked Keychain and denied quarantine
    // from the clipboard tests and the TLS simulator running in other processes.
    const CHILD: &str = "MAILGULL_QA_PLATFORM";
    if std::env::var_os(CHILD).is_none() {
        let home = std::env::temp_dir().join(unique());
        fs::create_dir(&home)?;
        let result = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "ui::window_tests::isolated_startup_and_denied_system_operations",
                "--nocapture",
            ])
            .env(CHILD, &home)
            .env("MAILGULL_HOME", &home)
            .output()?;
        fs::remove_dir_all(home)?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8(result.stdout)?.contains("1 passed"));
        return Ok(());
    }
    let root = mailgull::store::base();
    assert_eq!(root, PathBuf::from(std::env::var_os(CHILD).unwrap()));
    assert!(root.read_dir()?.next().is_none());
    check_menu_bar(&root)?;
    native::startup_error("unavailable cache");
    assert_eq!(
        fs::read_to_string(root.join("qa-startup-error"))?,
        "unavailable cache"
    );
    assert!(native::open_https("https://example.test/").is_err());
    assert!(native::secret("missing")?.is_none());
    assert!(native::put_secret("blocked", "value").is_err());
    native::delete_secret("missing")?;
    let output = root.join("part.pdf");
    fs::write(&output, b"existing")?;
    assert!(
        native::write_attachment(&output, b"changed")
            .unwrap_err()
            .to_string()
            .contains("隔离")
    );
    assert_eq!(fs::read(output)?, b"existing");
    assert!(
        !root
            .read_dir()?
            .flatten()
            .any(|f| f.file_name().to_string_lossy().starts_with(".mailgull-"))
    );

    let mut context = TestAppContext::single();
    let view = context.add_window(|w, cx| {
        let mut a = Mailbox::new(
            w,
            cx,
            Startup {
                auto_update: true,
                ..startup()
            },
        );
        a.signal = Some(async_channel::unbounded().0);
        a
    });
    let wait = |context: &mut TestAppContext, condition: fn(&Mailbox) -> bool| -> Result<()> {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            context.run_until_parked();
            if view.update(context, |a, _, _| condition(a))? {
                return Ok(());
            }
            ensure!(
                Instant::now() < end,
                "timed out waiting for the background result"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    fs::write(
        root.join("qa-responses.json"),
        br#"{"GET api.github.com/repos/imal1/MailGull/releases/latest":{"status":503}}"#,
    )?;
    context.run_until_parked();
    context.executor().advance_clock(Duration::from_secs(4));
    wait(&mut context, |a| a.update.error && !a.update.checking)?;
    view.update(&mut context, |a, w, cx| {
        assert!(a.banner.is_none());
        a.perform(Act::Import, w, cx);
        assert!(a.file_panel_open);
        a.perform(Act::Import, w, cx);
    })?;
    wait(&mut context, |a| !a.file_panel_open)?;
    view.update(&mut context, |a, w, cx| {
        assert!(a.status.is_empty() && a.account() == LOCAL);
        a.perform(Act::Server(account::Action::New), w, cx);
        a.set("mx_email", "user@gmail.com", cx);
        a.edited("mx_email", cx);
        assert!(!a.editors.contains_key("mx_client") && !a.editors.contains_key("mx_tenant"));
        assert!(a.read_server(cx).auth == mail::Auth::Google);
        assert_eq!(
            a.read_server(cx).client_id,
            oauth::google_client_id().unwrap_or_default()
        );
        if oauth::google_client_id().is_none() {
            a.perform(Act::Server(account::Action::Submit), w, cx);
            assert!(
                a.server
                    .result
                    .as_ref()
                    .is_some_and(|(bad, msg)| *bad && msg.contains("网页登录"))
            );
            assert!(a.server.pending.is_none() && !a.file_panel_open);
        }
        a.perform(Act::Close, w, cx);
        a.perform(Act::Login, w, cx);
        if oauth::google_client_id().is_none() {
            assert!(
                a.banner
                    .as_ref()
                    .is_some_and(|b| b.bad && b.message.contains("网页登录"))
            );
        }
        assert!(!a.file_panel_open);
    })?;
    if std::env::var_os("MAILGULL_QA_EXPECT_REGISTERED").is_some() {
        assert!(oauth::google_client_id().is_some() && mail::microsoft_client_id().is_some());
    }
    if let Some(id) = oauth::google_client_id() {
        wait(&mut context, |a| {
            a.status.contains("系统浏览器无法打开链接")
        })?;
        let request = url::Url::parse(&fs::read_to_string(root.join("qa-url"))?)?;
        assert_eq!(request.host_str(), Some("accounts.google.com"));
        assert_eq!(request.path(), "/o/oauth2/v2/auth");
        let fields = request
            .query_pairs()
            .into_owned()
            .collect::<BTreeMap<_, _>>();
        assert_eq!(fields["client_id"], id);
        assert_eq!(fields["code_challenge_method"], "S256");
        assert!(!fields.contains_key("client_secret"));
        assert!(fields["redirect_uri"].starts_with("http://127.0.0.1:"));
        assert!(fields["scope"].contains("gmail.modify"));
    }
    if let Some(id) = mail::microsoft_client_id() {
        view.update(&mut context, |a, w, cx| {
            a.perform(Act::Server(account::Action::New), w, cx);
            a.set("mx_email", "new@outlook.com", cx);
            a.edited("mx_email", cx);
            assert_eq!(a.read_server(cx).client_id, id);
            a.perform(Act::Server(account::Action::Submit), w, cx);
            assert!(a.server.pending.is_some() && !a.file_panel_open);
        })?;
        wait(&mut context, |a| a.server.pending.is_none())?;
        let request = url::Url::parse(&fs::read_to_string(root.join("qa-url"))?)?;
        assert_eq!(request.host_str(), Some("login.microsoftonline.com"));
        assert_eq!(request.path(), "/common/oauth2/v2.0/authorize");
        assert!(
            request
                .query_pairs()
                .any(|(k, v)| k == "client_id" && v == id)
        );
        view.update(&mut context, |a, w, cx| a.perform(Act::Close, w, cx))?;
    }
    view.update(&mut context, |a, _, _| {
        assert_eq!(a.directory.accounts, [LOCAL])
    })?;
    // Existing protocol accounts keep their client binding. The test bridge
    // rejects the browser request without presenting a system dialog.
    for (provider, address, id) in [
        (
            mail::Provider::Google,
            "legacy@gmail.com",
            "legacy.apps.googleusercontent.com",
        ),
        (
            mail::Provider::Microsoft365,
            "legacy@example.test",
            "12345678-1111-2222-3333-444444444444",
        ),
    ] {
        view.update(&mut context, |a, w, cx| {
            let mut cfg = provider.config(address, mail::Receive::Imap);
            cfg.client_id = id.into();
            a.directory.active = address.into();
            a.settings.mail = Some(cfg.clone());
            a.perform(Act::Server(account::Action::Edit), w, cx);
            assert_eq!(a.read_server(cx), cfg);
            let _ = a.server_form(cx);
            if provider == mail::Provider::Google {
                a.perform(Act::Server(account::Action::GooglePassword), w, cx);
                let _ = a.server_form(cx);
                a.perform(Act::Server(account::Action::GooglePassword), w, cx);
                assert_eq!(a.read_server(cx), cfg);
            }
            a.perform(Act::Server(account::Action::Submit), w, cx);
            assert!(a.server.pending.is_some() && !a.file_panel_open);
            let _ = a.server_form(cx);
        })?;
        wait(&mut context, |a| a.server.pending.is_none())?;
        view.update(&mut context, |a, w, cx| {
            assert!(
                a.server
                    .result
                    .as_ref()
                    .is_some_and(|(bad, msg)| *bad && msg.contains("浏览器"))
            );
            assert!(!a.file_panel_open && a.read_server(cx).client_id == id);
            a.perform(Act::Close, w, cx);
        })?;
    }
    assert!(!root.join("qa-unexpected-request").exists());
    context.quit();
    Ok(())
}

#[::core::prelude::v1::test]
fn auto_dark_tracks_system_appearance_and_manual_override() -> Result<()> {
    with_mailbox(|a, w, cx| {
        assert!(!a.settings.auto_dark && !a.dark());
        a.system_dark = true;
        a.perform(Act::ToggleSetting("auto-dark"), w, cx);
        assert!(a.settings.auto_dark && a.dark() && a.editors["q"].read(cx).dark);
        a.sync_system_appearance(w, cx);
        assert!(!a.system_dark && !a.dark() && !a.editors["q"].read(cx).dark);
        a.perform(Act::ToggleSetting("dark"), w, cx);
        assert!(!a.settings.auto_dark && a.settings.dark && a.dark());
        a.perform(Act::ToggleSetting("auto-dark"), w, cx);
        assert!(a.settings.auto_dark && !a.dark());
        a.perform(Act::ToggleSetting("auto-dark"), w, cx);
        assert!(!a.settings.auto_dark && !a.settings.dark && !a.dark());
        Ok(())
    })
}
