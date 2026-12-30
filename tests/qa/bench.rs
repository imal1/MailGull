use super::*;
pub(crate) fn options() -> (bool, bool, bool, bool) {
    let has = |name: &str| std::env::args_os().any(|arg| arg == name);
    let offscreen = has("--bench-offscreen");
    (
        has("--ui-test"),
        offscreen,
        has("--self-check"),
        offscreen || has("--bench-ui"),
    )
}

pub(crate) fn startup(qa_window: bool, perf: bool) -> Result<Startup> {
    let mut dir = Directory {
        active: LOCAL.into(),
        accounts: vec![LOCAL.into()],
        ..Directory::default()
    };
    if !perf {
        if qa_window {
            qa::prepare(&mut dir)?;
        }
        return Startup::open(dir, false);
    }
    let db_path = path();
    ensure!(db_path.is_file(), "请先创建合成邮件基准数据库");
    let db = Store::open(&db_path).context("无法打开本地邮箱")?;
    let settings = db.settings().context("无法读取账号设置")?;
    if settings.mail.is_some() {
        ensure!(
            db.get("fixture")?.as_deref() == Some("mixed-v2")
                && settings.account == "mailgull@example.test",
            "仅允许使用合成普通邮箱基准数据"
        );
        dir.active = settings.account.clone();
        dir.accounts = vec![dir.active.clone()];
    }
    Ok(Startup {
        dir,
        db,
        db_path,
        settings,
        perf: true,
        auto_update: false,
    })
}

fn path() -> PathBuf {
    std::env::var_os("MAILGULL_BENCH_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/perf-100000.sqlite"))
}
pub(super) const CASES: [&str; 15] = [
    "本月",
    "发票",
    "is:unread",
    "has:attachment filename:pdf",
    "subject:review",
    "from:member42",
    "报销材料",
    "\"project delivery\"",
    "in:inbox -is:starred",
    "{from:member42 from:member20}",
    "category:updates",
    "is:important 付款",
    "team12",
    "本月电子发票",
    "after:2020/01/01",
];
pub(super) struct Perf {
    samples: Vec<f64>,
    first: Vec<f64>,
    started: Instant,
    initial: Option<f64>,
}
impl Perf {
    pub(super) fn new() -> Self {
        Self {
            samples: vec![],
            first: vec![],
            started: Instant::now(),
            initial: None,
        }
    }
    pub(super) fn stats(values: &[f64]) -> serde_json::Value {
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        let q = |f: f64| sorted[(sorted.len() as f64 * f).ceil() as usize - 1];
        serde_json::json!({"n":sorted.len(),"p50":q(0.5),"p95":q(0.95),"p99":q(0.99),"max":sorted.last()})
    }
}
pub(super) fn record(app: &mut Mailbox, elapsed: f64, cx: &mut Context<Mailbox>) {
    let Some(perf) = &mut app.perf else {
        return;
    };
    if perf.initial.is_none() {
        perf.initial = Some(perf.started.elapsed().as_secs_f64() * 1000.);
    } else {
        if app.page.rows.len() != 50 {
            eprintln!("bench: incomplete page {}", app.page.rows.len());
            cx.quit();
            return;
        }
        if perf.first.len() < CASES.len() {
            perf.first.push(elapsed);
        } else {
            perf.samples.push(elapsed);
        }
    }
    if perf.samples.len() >= 300 {
        let report = serde_json::json!({"records":app.db.ids("SELECT count(*) FROM mail",[]).ok().and_then(|v|v.first().copied()),"page":50,"initial_frame_ms":perf.initial,"unit":"ms","first":Perf::stats(&perf.first),"warm":Perf::stats(&perf.samples),"samples":perf.samples,"first_samples":perf.first,"queries":CASES,"scope":"submit through GPUI post-render callback"});
        let _ = std::fs::create_dir_all("reports");
        std::fs::write(
            "reports/ui.json",
            serde_json::to_vec_pretty(&report).unwrap(),
        )
        .expect("无法写入测量结果");
        println!("{}", report["warm"]);
        cx.quit();
        return;
    }
    let i = perf.samples.len() + perf.first.len();
    app.query = CASES[i % CASES.len()].to_string();
    app.sort = if i % 2 == 0 {
        Sort::Recent
    } else {
        Sort::Relevant
    };
    app.set("q", &app.query, cx);
    app.submit(0);
}

pub(crate) fn self_check(window: Task<Result<WindowHandle<Mailbox>>>, cx: &mut App) {
    cx.spawn(async move|cx:&mut AsyncApp|{
        let check=async{
            let window=window.await?;
            let handle:AnyWindowHandle=window.into();
            let fonts=cx.update(|cx|cx.text_system().all_font_names().len());
            ensure!(fonts>0,"未启用系统字体引擎，无法渲染文字");
            let glyphs=handle.update(cx,|_,w,_|{
                let sample="MailGull 邮件";
                let run=TextRun{len:sample.len(),font:w.text_style().font(),color:rgb(0).into(),..Default::default()};
                let line=w.text_system().shape_line(sample.into(),px(14.),&[run],None);
                line.runs.iter().flat_map(|r|r.glyphs.iter()).filter(|g|g.id.0>1).count()
            })?;
            ensure!(glyphs>0,"字体字形映射异常，无法渲染文字");
            window.update(cx, |app, _, _| {
                ensure!(app.db.ids("SELECT id FROM mail LIMIT 1", [])?.is_empty(), "自检邮箱非空");
                app.db.upsert(&Message {
                    uid: "self-check".into(), thread: "self-check".into(),
                    subject: "MailGull 自检".into(), labels: vec!["INBOX".into()], ts: now(),
                    ..Default::default()
                })
            })??;
            let mut timings=Vec::new();
            for q in ["in:inbox","subject:MailGull"]{
                window.update(cx,|app,_,cx|{app.query=q.to_owned();app.set("q",q,cx);app.submit(0);})?;
                while window.update(cx,|app,_,_|app.searching)?{cx.background_executor().timer(Duration::from_millis(5)).await;}
                handle.update(cx,|_,w,cx|{w.draw(cx).clear(cx);})?;
                let count=window.update(cx,|app,_,_|app.page.rows.len())?;
                ensure!(count==1,"自检搜索结果异常");
                timings.push(serde_json::json!({"query":q,"rows":count,"elapsed_from_start":crate::elapsed_ms()}));
            }
            window.update(cx,|app,_,_|app.db.integrity())??;
            println!("{}",serde_json::json!({"application":"MailGull","status":"passed","sqlite":rusqlite::version(),"sqliteVersion":rusqlite::version_number(),"fonts":fonts,"glyphs":glyphs,"scope":"ui-tests executable, isolated search check, FTS, text shaping, hidden GPUI window layout","checks":timings}));
            Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=check{eprintln!("{e:#}");std::process::exit(1);}
        cx.update(|cx|cx.quit());
    }).detach();
}
