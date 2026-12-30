mod editor;
mod icons;
mod runtime;
mod ui;

use gpui::{prelude::*, *};
use std::io::Write;
actions!(mailgull, [Quit, NewMail, Search, CheckUpdate]);

#[cfg(feature = "ui-tests")]
static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
#[cfg(feature = "ui-tests")]
fn elapsed_ms() -> f64 {
    STARTED
        .get()
        .map(|t| t.elapsed().as_secs_f64() * 1000.)
        .unwrap_or_default()
}
fn main() {
    #[cfg(feature = "ui-tests")]
    STARTED.get_or_init(std::time::Instant::now);
    // Reject retired and unsupported shortcuts before opening any account.
    for arg in std::env::args_os().skip(1) {
        if !arg.as_encoded_bytes().starts_with(b"--") {
            continue;
        }
        #[cfg(feature = "ui-tests")]
        if matches!(
            arg.to_str(),
            Some("--ui-test" | "--self-check" | "--bench-ui" | "--bench-offscreen")
        ) {
            continue;
        }
        eprintln!("该启动参数已停用，请正常启动 MailGull");
        std::process::exit(2);
    }
    #[cfg(not(feature = "ui-tests"))]
    let (qa, offscreen, smoke, perf) = (false, false, false, false);
    #[cfg(feature = "ui-tests")]
    let (qa, offscreen, smoke, perf) = ui::bench::options();
    #[cfg(feature = "ui-tests")]
    if qa || smoke {
        let empty = std::env::var_os("MAILGULL_HOME")
            .and_then(|dir| std::fs::read_dir(dir).ok())
            .is_some_and(|mut dir| dir.next().is_none());
        if !empty {
            eprintln!("自检需要单独的空目录 MAILGULL_HOME");
            std::process::exit(2);
        }
    }
    #[cfg(feature = "ui-tests")]
    if perf || smoke || qa {
        if perf && !offscreen {
            let _ = std::fs::remove_file("reports/ui.json");
        }
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(if offscreen || qa {
                120
            } else {
                45
            }));
            eprintln!("测试未在时限内完成，请确认有可用的图形会话。");
            std::process::exit(124);
        });
    }
    let mut lock = None;
    if !perf {
        let base = mailgull::store::base();
        if let Err(e) = mailgull::store::private_dir(&base) {
            eprintln!("{e}");
            return;
        }
        let handle = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(base.join("instance.lock"));
        if let Ok(mut file) = handle {
            use std::os::fd::AsRawFd;
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
                eprintln!("MailGull 已在运行");
                return;
            }
            let _ = file.set_len(0);
            let _ = write!(file, "{}", std::process::id());
            lock = Some(file);
        } else {
            eprintln!("无法锁定本地邮箱目录，请检查读写权限");
            std::process::exit(1);
        }
    }
    #[cfg(feature = "ui-tests")]
    let startup = if qa || smoke || perf {
        ui::bench::startup(qa, perf)
    } else {
        ui::Startup::load()
    };
    #[cfg(not(feature = "ui-tests"))]
    let startup = ui::Startup::load();
    let startup = match startup {
        Ok(value) => value,
        Err(e) => {
            let reason = format!("{e:#}");
            eprintln!("{reason}");
            if !perf && !qa && !smoke {
                mailgull::native::startup_error(&reason);
            }
            std::process::exit(1);
        }
    };
    let interactive = !qa && !perf && !smoke;
    let mut platform = gpui_platform::application().with_assets(icons::Icons);
    if interactive && startup.menu_only() {
        // On macOS this applies the accessory policy before AppKit registers with the Dock.
        platform = platform.with_windowing(WindowingRequest::Headless);
    }
    let (sender, incoming) = async_channel::unbounded();
    if interactive {
        let reopen = sender.clone();
        platform.on_reopen(move |_| {
            let _ = reopen.try_send(None);
        });
        platform.on_open_urls(move |urls| {
            let _ = sender.try_send(Some(urls));
        });
    }
    platform.run(move |cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-n", NewMail, None),
            KeyBinding::new("cmd-f", Search, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_menus(vec![
            Menu {
                name: "MailGull".into(),
                disabled: false,
                items: vec![
                    MenuItem::action("检查更新…", CheckUpdate),
                    MenuItem::action("退出 MailGull", Quit),
                ],
            },
            Menu {
                name: "邮件".into(),
                disabled: false,
                items: vec![
                    MenuItem::action("写邮件", NewMail),
                    MenuItem::action("搜索邮件", Search),
                ],
            },
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        // Start at the floating window size from the design. Bounds::centered
        // limits it to the display's usable area on smaller screens.
        let initial_size = if qa || perf || smoke {
            // The existing automation and performance measurements use this viewport.
            size(px(1280.), px(820.))
        } else {
            size(px(1367.), px(913.))
        };
        let mut bounds = Bounds::centered(None, initial_size, cx);
        // An odd-sized work area can center the window on a half point. AppKit
        // otherwise rounds its two edges outwards, adding a row or column.
        bounds.origin.x = bounds.origin.x.round();
        bounds.origin.y = bounds.origin.y.round();
        let window = cx.open_window(
            WindowOptions {
                show: !qa && !offscreen && !smoke,
                focus: !qa && !offscreen && !smoke,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_background: WindowBackgroundAppearance::Transparent,
                titlebar: Some(TitlebarOptions {
                    title: Some("MailGull".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(18.), px(25.))),
                }),
                window_min_size: Some(size(px(880.), px(560.))),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let mut app = ui::Mailbox::new(window, cx, startup);
                    if interactive {
                        app.install_menu_bar(window, cx);
                    }
                    app
                })
            },
        );
        #[cfg(feature = "ui-tests")]
        if qa || offscreen {
            ui::qa::start(window, offscreen, cx);
            return;
        }
        #[cfg(feature = "ui-tests")]
        if smoke {
            ui::bench::self_check(window, cx);
            return;
        }
        cx.spawn(async move |cx: &mut AsyncApp| {
            let window = match window.await {
                Ok(window) => window,
                Err(error) => {
                    eprintln!("无法打开 MailGull 窗口 {error:#}");
                    cx.update(|cx| cx.quit());
                    return;
                }
            };
            while let Ok(urls) = incoming.recv().await {
                if window
                    .update(cx, |app, w, cx| {
                        cx.activate(true);
                        w.activate_window();
                        if let Some(urls) = urls {
                            app.open_urls(urls, w, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.activate(true);
    });
    drop(lock);
}
