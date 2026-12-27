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

fn respond_once(reply: String) -> Result<(String, std::thread::JoinHandle<Result<()>>)> {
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
        stream.write_all(reply.as_bytes())?;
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
        (true, "Group/routed"),
        (true, " group/switch "),
    ] {
        s.model_local_confirmed = consent;
        s.model = name.into();
        assert!(ai::run(&s, "", Task::Summary, "synthetic", &[], |_| true).is_err());
    }
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    Ok(())
}
