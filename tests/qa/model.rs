//! Explicitly scripted local protocol fixture. It cannot contact an upstream.
use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
};

fn server() -> Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let endpoint = format!("http://{}/v1", listener.local_addr()?);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = respond(stream);
        }
    });
    Ok(endpoint)
}

fn respond(mut stream: std::net::TcpStream) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut input = BufReader::new(&stream);
    let mut first = String::new();
    input.read_line(&mut first)?;
    let mut n = 0usize;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some(s) = line.to_lowercase().strip_prefix("content-length:") {
            n = s.trim().parse()?;
        }
        ensure!(
            !line.to_ascii_lowercase().starts_with("authorization:"),
            "unexpected model key"
        );
    }
    ensure!(n < 500000);
    let mut body = vec![0; n];
    input.read_exact(&mut body)?;
    let (content_type, result) = if first.starts_with("GET /v1/models ") {
        ensure!(body.is_empty());
        (
            "application/json",
            json!({"data":[{"id":"test-device"}]}).to_string(),
        )
    } else {
        ensure!(first.starts_with("POST /v1/chat/completions "));
        let request: serde_json::Value = serde_json::from_slice(&body)?;
        let args = &request["messages"];
        let cmd = args[0]["content"].as_str().unwrap_or_default();
        let user: serde_json::Value =
            serde_json::from_str(args[1]["content"].as_str().unwrap_or_default())?;
        let messages = user["sources"].as_array().unwrap();
        ensure!(messages.iter().all(|msg| msg.get("headers").is_none()
            && msg.get("html").is_none()
            && msg.get("parts").is_none()));
        let text = if cmd.contains("将问题转换") {
            ensure!(messages.is_empty());
            "has:attachment 发票"
        } else if cmd.contains("根据结果直接") {
            ensure!(user["input"] == "财务团队发了哪些发票" && !messages.is_empty());
            "财务团队发送了本月报销通知，发票随邮件附上。[1]"
        } else if cmd.contains("主题动态") {
            r#"[{"source":1,"title":"核对收件箱设计稿","detail":"林知夏希望明天下午过一遍交互说明","kind":"todo","priority":1},{"source":2,"title":"周五的评审","detail":"阅读体验和字体大小已列入议程","kind":"topic","priority":2},{"source":999,"title":"越界引用","kind":"topic"}]"#
        } else if cmd.contains("概括会话") {
            "请在明天下午前查看交互说明。[1]"
        } else if cmd.contains("三条") {
            r#"["收到，我先看一下附件。","谢谢，请再发一下时间安排。","我需要先确认明天的日程。"]"#
        } else if cmd.contains("续写") {
            ensure!(messages.is_empty());
            " 我会提前读完交互说明。"
        } else if cmd.contains("schema.org") {
            r#"{"@type":"Order","orderNumber":"TEST2026","priceCurrency":"CNY","price":"100"}"#
        } else if cmd.contains("翻译") {
            "Please review the design notes by tomorrow."
        } else if cmd.contains("自然亲切") {
            "谢谢你整理这些材料。"
        } else if cmd.contains("精简草稿") {
            "收到，谢谢。"
        } else if cmd.contains("语法及标点") {
            "附件已经收到，谢谢。"
        } else {
            "感谢分享，我会提前阅读。"
        };
        if request["stream"] == true {
            let event = json!({"choices":[{"delta":{"content":text}}]});
            (
                "text/event-stream",
                format!("data: {event}\r\n\r\ndata: [DONE]\r\n\r\n"),
            )
        } else {
            (
                "application/json",
                serde_json::to_string_pretty(&json!({"choices":[{"message":{"content":text}}]}))?,
            )
        }
    };
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{result}",
        result.len()
    )?;
    Ok(())
}
async fn wait(window: Handle, cx: &mut AsyncApp, model_list: bool) -> Result<()> {
    let start = Instant::now();
    loop {
        let finished = window.update(cx, |app, _, _| {
            if app.ai.error {
                bail!("本机协议测试失败 {}", app.ai.output);
            }
            if let Some(b) = &app.banner
                && b.bad
            {
                bail!("本机模型面板 {}", b.message);
            }
            Ok(if model_list {
                !app.models.is_empty()
            } else {
                !app.ai.loading
            })
        })??;
        if finished {
            return Ok(());
        }
        ensure!(start.elapsed() < Duration::from_secs(8), "model timed out");
        cx.background_executor()
            .timer(Duration::from_millis(3))
            .await;
    }
}

pub(super) async fn exercise(
    window: Handle,
    rx: &async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let endpoint = server()?;
    window.update(cx, |app, _, cx| {
        // A saved reference can outlive the credential. Never send an empty bearer.
        app.settings.model_url = endpoint.clone();
        app.settings.model_key_saved = true;
        app.set("endpoint", endpoint, cx);
        app.banner = None;
    })?;
    action(window, Act::Models, cx)?;
    wait(window, cx, true).await?;
    let model = window.update(cx, |app, _, _| app.models[0].clone())?;
    ensure!(model == "test-device");
    action(window, Act::PickModel(model), cx)?;
    action(window, Act::ToggleSetting("local"), cx)?;
    action(window, Act::SaveConfig, cx)?;
    window.update(cx, |app, _, _| app.banner = None)?;
    action(window, Act::Screen(Screen::InboxAI), cx)?;
    wait(window, cx, false).await?;
    ensure!(window.update(cx, |app, _, _| app.ai.items.len())? == 2);
    let id = window.update(cx, |app, _, _| app.ai.items[0].id)?;
    action(window, Act::Done(id), cx)?;
    ensure!(window.update(cx, |app, _, _| app.done.contains(&id))?);
    action(window, Act::Done(id), cx)?;
    render(window, Some("ai-inbox"), cx)?;
    action(window, Act::Nav("in:inbox".into()), cx)?;
    ready(window, rx, cx).await?;
    window.update(cx, |app, _, cx| {
        app.set("q", "财务团队发了哪些发票", cx);
        app.edited("q", cx);
    })?;
    action(window, Act::Ask(Assist::Interpret), cx)?;
    wait(window, cx, false).await?;
    ready(window, rx, cx).await?;
    render(window, None, cx)?;
    let handle: AnyWindowHandle = window.into();
    handle.update(cx, |_, w, cx| w.simulate_next_frame(cx))?;
    wait(window, cx, false).await?;
    ensure!(
        window.update(cx, |app, _, _| !app.ai.sources.is_empty()
            && app.ai.output.contains("[1]")
            && app.query.contains("发票"))?,
        "invalid natural language search"
    );
    render(window, Some("ai-search"), cx)?;
    let source = window.update(cx, |app, _, _| app.ai.sources[0])?;
    action(window, Act::AiSource(source), cx)?;
    ready(window, rx, cx).await?;
    action(window, Act::AskMessage(Assist::Summary, source), cx)?;
    wait(window, cx, false).await?;
    ensure!(window.update(cx, |app, _, _| app.ai.sources == [source]
        && !app.ai.output.is_empty())?);
    action(window, Act::ToggleSetting("stream"), cx)?;
    for task in [
        Assist::Summary,
        Assist::Translate,
        Assist::Card,
        Assist::Reply,
    ] {
        action(window, Act::Ask(task), cx)?;
        wait(window, cx, false).await?;
        ensure!(window.update(cx, |app, _, _| !app.ai.output.trim().is_empty())?);
        if task == Assist::Card {
            ensure!(window.update(cx, |app, _, _| !app.ai.cards.is_empty())?);
            let count = window.update(cx, |app, _, _| {
                app.reader.messages.last().unwrap().cards.len()
            })?;
            action(window, Act::AcceptCard(0), cx)?;
            ensure!(window.update(
                cx,
                |app, _, _| app.reader.messages.last().unwrap().cards.len() == count + 1
            )?);
        }
        if task == Assist::Translate {
            action(window, Act::ToggleTranslation, cx)?;
            ensure!(window.update(cx, |app, _, _| app.ai.hidden)?);
            action(window, Act::ToggleTranslation, cx)?;
        }
    }
    ensure!(window.update(cx, |app, _, _| app.ai.replies.len() == 3)?);
    action(window, Act::PickReply(0), cx)?;
    ensure!(window.update(cx, |app, _, _| app.draft.is_some() && app.queue.is_empty())?);
    action(window, Act::Discard, cx)?;
    action(window, Act::Back, cx)?;
    action(window, Act::Compose, cx)?;
    let old = "已收到附件。";
    window.update(cx, |app, _, cx| {
        app.set("body", old, cx);
        app.edited("body", cx);
    })?;
    action(window, Act::Ask(Assist::Complete), cx)?;
    wait(window, cx, false).await?;
    ensure!(window.update(cx, |app, _, cx| app.get("body", cx) == old
        && app.editors["body"].read(cx).suggesting())?);
    render(window, Some("ai-write"), cx)?;
    handle.update(cx, |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("tab").unwrap(), cx)
    })?;
    ensure!(
        window.update(cx, |app, _, cx| app.get("body", cx).contains("提前读完"))?,
        "Tab did not commit the suggestion"
    );
    for task in [
        Assist::Friendly,
        Assist::Polish,
        Assist::Proofread,
        Assist::Shorten,
    ] {
        action(window, Act::Ask(task), cx)?;
        wait(window, cx, false).await?;
        ensure!(window.update(cx, |app, _, cx| app.get("body", cx).contains("提前读完"))?);
    }
    action(window, Act::UseAi, cx)?;
    ensure!(
        window.update(cx, |app, _, cx| app.get("body", cx) == "收到，谢谢。"
            && app.queue.is_empty())?
    );
    render(window, None, cx)?;
    handle.update(cx, |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("cmd-z").unwrap(), cx)
    })?;
    ensure!(
        window.update(cx, |app, _, cx| app.get("body", cx).contains("提前读完"))?,
        "undo accepted revision"
    );
    action(window, Act::Discard, cx)?;
    action(window, Act::ToggleSetting("stream"), cx)?;
    action(window, Act::ToggleSetting("local"), cx)?;
    action(window, Act::SaveConfig, cx)?;
    window.update(cx, |app, _, _| app.banner = None)?;
    Ok(())
}
