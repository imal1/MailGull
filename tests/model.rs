use anyhow::Result;
use mailgull::{
    ai::{self, Task},
    model::Settings,
    native,
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    time::Duration,
};

fn respond_once(reply: impl AsRef<[u8]>) -> Result<(String, std::thread::JoinHandle<Result<()>>)> {
    let reply = reply.as_ref().to_vec();
    let sock = TcpListener::bind("127.0.0.1:0")?;
    let addr = format!("http://{}", sock.local_addr()?);
    let server = std::thread::spawn(move || {
        let (mut stream, _) = sock.accept()?;
        stream.set_read_timeout(Some(Duration::from_secs(4)))?;
        let mut reader = BufReader::new(&stream);
        let mut len = 0;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line)? == 0 || line == "\r\n" {
                break;
            }
            if let Some(size) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                len = size.trim().parse()?;
            }
        }
        let mut body = vec![0; len];
        reader.read_exact(&mut body)?;
        stream.write_all(&reply)?;
        Ok(())
    });
    Ok((addr, server))
}
#[test]
fn never_follow_model_gateway_redirects() -> Result<()> {
    let other = TcpListener::bind("127.0.0.1:0")?;
    other.set_nonblocking(true)?;
    let (url, server) = respond_once(format!(
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{}/attempt\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        other.local_addr()?
    ))?;
    let reply = native::request("POST", &url, "synthetic", "application/json", b"{}", None)?;
    server.join().unwrap()?;
    assert_eq!(reply.status, 307);
    assert_eq!(
        other.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    Ok(())
}
#[test]
fn unavailable_and_invalid_models_leave_text_unmodified() -> Result<()> {
    let socket = TcpListener::bind("127.0.0.1:0")?;
    let mut s = Settings {
        model_local_confirmed: true,
        model: "device".into(),
        model_url: format!("http://{}", socket.local_addr()?),
        ..Settings::default()
    };
    drop(socket);
    let mut result = String::new();
    assert!(
        ai::run(&s, "", Task::Polish, "synthetic", &[], |p| {
            result.push_str(p);
            true
        })
        .is_err()
    );
    assert!(result.is_empty());
    for payload in [
        "data: {invalid}\n",
        "data: {\"error\":\"invalid model\"}\n",
        "data: [DONE]\n",
    ] {
        let (url, server) = respond_once(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        ))?;
        s.model_url = url;
        assert!(ai::run(&s, "", Task::Summary, "synthetic", &[], |_| true).is_err());
        server.join().unwrap()?;
    }
    Ok(())
}
#[test]
fn local_consent_is_required_even_with_loopback_proxy() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let mut s = Settings {
        model_url: format!("http://{}/v1", listener.local_addr()?),
        model: "local".into(),
        ..Settings::default()
    };
    for (consent, name) in [
        (false, "local"),
        (false, "group/cheap-first"),
        (true, ""),
        (true, "   "),
    ] {
        s.model_local_confirmed = consent;
        s.model = name.into();
        assert!(ai::run(&s, "", Task::Summary, "synthetic", &[], |_| true).is_err());
    }
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n";
    let (url, server) = respond_once(format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ))?;
    s.model_url = url;
    s.model_local_confirmed = true;
    s.model = "group/cheap-first".into();
    assert_eq!(
        ai::run(&s, "", Task::Summary, "synthetic", &[], |_| true)?,
        "ok"
    );
    server.join().unwrap()?;
    Ok(())
}

#[test]
fn local_queries_and_structured_model_results_preserve_source_boundaries() -> Result<()> {
    let today = chrono::NaiveDate::from_ymd_opt(2025, 4, 8).unwrap();
    for (words, expected) in [
        ("PDF附件", "filename:pdf"),
        ("Excel附件", "filename:xls"),
        ("图片附件", "has:image"),
    ] {
        let q = ai::local_intent(words, today).expect("local file intent");
        assert!(q.contains(expected), "{q}");
    }
    assert!(ai::local_intent("unrecognized", today).is_none());
    assert!(
        !ai::local_intent("今天发来的邮件", today)
            .unwrap()
            .contains("from:")
    );
    assert_eq!(
        ai::citations("[a] [ [1] [2] [1] [3]", 2),
        ("[a] [ [1] [2] [1] 〔无对应来源〕".into(), vec![0, 1])
    );
    assert_eq!(ai::replies(" direct response  "), ["direct response"]);
    assert!(ai::replies("{}").is_empty());
    let items = ai::inbox(
        r#"[{"source":1},{"source":2,"title":"x","kind":"other"},
        {"source":0,"kind":"todo","title":"invalid"},
        {"source":2,"title":"valid","kind":"topic","priority":99},
        {"source":2,"title":"duplicate","kind":"topic"}]"#,
        &[10, 11],
    )?;
    assert_eq!(items.len(), 1);
    assert_eq!(
        (items[0].id, items[0].priority, items[0].title.as_str()),
        (11, 3, "valid")
    );
    let titles = [
        Task::Summary,
        Task::Overview,
        Task::Inbox,
        Task::Reply,
        Task::Translate,
        Task::Polish,
        Task::Proofread,
        Task::Friendly,
        Task::Shorten,
        Task::Complete,
        Task::Card,
        Task::Interpret,
    ]
    .map(Task::title);
    assert_eq!(
        titles
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        titles.len()
    );
    Ok(())
}

#[test]
fn model_stream_handles_final_fragment_cancellation_and_trailing_data() -> Result<()> {
    let piece = r#"data: {"choices":[{"delta":{"content":"one"}}]}"#;
    for (payload, accept, expected) in [
        (piece.to_string(), true, Some("one")),
        (
            format!(": keepalive\nevent: message\n{piece}\n\ndata: [DONE]\n{piece}\n"),
            true,
            Some("one"),
        ),
        (format!("{piece}\n{piece}"), true, Some("oneone")),
        (piece.to_string(), false, None),
        (format!("{piece}\n"), false, None),
        ("data: [DONE]".into(), true, None),
        ("data: {bad".into(), true, None),
    ] {
        let (url, server) = respond_once(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        ))?;
        let settings = Settings {
            model_local_confirmed: true,
            model: "fixed".into(),
            model_url: url,
            ..Default::default()
        };
        let answer = ai::run(&settings, "", Task::Summary, "", &[], |_| accept);
        server.join().unwrap()?;
        assert_eq!(answer.as_deref().ok(), expected, "{answer:?}");
    }
    Ok(())
}

#[test]
fn vacation_time_round_trip_keeps_precision_and_removes_hidden_markup() -> Result<()> {
    use mailgull::model::{Draft, Message, Part, Vacation, bits};
    let text = "2030-06-01 14:32";
    let time = Vacation::edit_time(text, &None)?;
    assert_eq!(Vacation::show_time(&time), text);
    let precise = Some((time.unwrap().parse::<i64>()? + 123).to_string());
    assert_eq!(Vacation::edit_time(text, &precise)?, precise);
    assert_eq!(Vacation::edit_time(" ", &precise)?, None);
    assert!(Vacation::edit_time("bad date", &None).is_err());
    let v = Vacation {
        response_body_html: "<script>hidden</script><style>.css</style><p>away</p>".into(),
        ..Default::default()
    };
    assert_eq!(v.body().trim(), "away");
    for name in ["scheduled", "chat", "all_mail", "all"] {
        assert_eq!(bits::label(name), 0);
    }
    let m = Message {
        parts: vec![Part {
            cid: "logo".into(),
            mime: "image/png".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(m.has(bits::IMAGE) && !m.has(bits::FILE));
    let mut d = Draft::blank();
    assert!(d.is_empty());
    d.files.push("file.txt".into());
    assert!(!d.is_empty());
    Ok(())
}

#[test]
fn json_responses_and_invalid_stream_chunks_fail_without_leaking_partial_results() -> Result<()> {
    assert!(
        native::Response {
            status: 204,
            bytes: vec![]
        }
        .json()?
        .is_null()
    );
    assert!(
        native::Response {
            status: 503,
            bytes: b"{}".to_vec()
        }
        .json()
        .unwrap_err()
        .to_string()
        .contains("503")
    );
    assert!(
        native::Response {
            status: 200,
            bytes: b"{".to_vec()
        }
        .json()
        .is_err()
    );
    for payload in [
        b"data: \xff\n".as_slice(),
        br#"data: {"choices":[{"delta":{"content":"is:unread\nin:inbox"}}]}"#,
    ] {
        let mut reply=format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",payload.len()).into_bytes();
        reply.extend_from_slice(payload);
        let (model_url, server) = respond_once(reply)?;
        let settings = Settings {
            model_url,
            model: "fixed".into(),
            model_local_confirmed: true,
            ..Default::default()
        };
        let result = ai::run(&settings, "", Task::Interpret, "search", &[], |_| true);
        server.join().unwrap()?;
        assert!(result.is_err(), "{result:?}");
    }
    Ok(())
}
