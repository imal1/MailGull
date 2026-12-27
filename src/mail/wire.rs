//! A single, bounded reader owns the connection. The plaintext phase can only
//! negotiate STARTTLS. Authentication and message data require a secure wire.
use super::{Auth, Endpoint, Tls};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned, pki_types::ServerName};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

pub(super) fn tls_config() -> Result<Arc<ClientConfig>> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    if let Some(cfg) = CONFIG.get() {
        return Ok(cfg.clone());
    }
    let mut roots = RootCertStore::empty();
    let certs = rustls_native_certs::load_native_certs();
    let (accepted, _) = roots.add_parsable_certificates(certs.certs);
    ensure!(accepted > 0, "无法读取本机受信任的根证书");
    let value = Arc::new(
        ClientConfig::builder_with_provider(rustls::crypto::aws_lc_rs::default_provider().into())
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );
    Ok(CONFIG.get_or_init(|| value).clone())
}

pub(super) struct Login<'a> {
    pub endpoint: &'a Endpoint,
    pub auth: Auth,
    pub secret: &'a str,
    pub tls: Arc<ClientConfig>,
}
impl Login<'_> {
    pub fn oauth(&self) -> bool {
        self.auth != Auth::Password
    }
    pub fn sasl(&self) -> String {
        let user = &self.endpoint.login;
        let secret = self.secret;
        if self.oauth() {
            STANDARD.encode(format!("user={user}\x01auth=Bearer {secret}\x01\x01"))
        } else {
            STANDARD.encode(format!("\0{user}\0{secret}"))
        }
    }
    pub fn user64(&self) -> String {
        STANDARD.encode(&self.endpoint.login)
    }
    pub fn password64(&self) -> String {
        STANDARD.encode(self.secret)
    }
}

enum Io {
    Socket(TcpStream),
    Secure(Box<StreamOwned<ClientConnection, TcpStream>>),
}
impl Read for Io {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Socket(s) => s.read(b),
            Self::Secure(s) => s.read(b),
        }
    }
}
impl Write for Io {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Socket(s) => s.write(b),
            Self::Secure(s) => s.write(b),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Socket(s) => s.flush(),
            Self::Secure(s) => s.flush(),
        }
    }
}
pub(super) struct Wire(BufReader<Io>);
impl Wire {
    pub fn connect(login: &Login<'_>) -> Result<Self> {
        let ep = login.endpoint;
        let endpoints = (ep.host.as_str(), ep.port)
            .to_socket_addrs()
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::HostUnreachable, e))
            .context("未能解析邮件服务器，请检查地址和网络")?;
        let end = Instant::now() + Duration::from_secs(18);
        let mut last = std::io::Error::from(std::io::ErrorKind::AddrNotAvailable);
        for addr in endpoints.take(12) {
            let remaining = end.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match TcpStream::connect_timeout(&addr, remaining.min(Duration::from_secs(6))) {
                Ok(stream) => {
                    stream.set_read_timeout(Some(Duration::from_secs(35)))?;
                    stream.set_write_timeout(Some(Duration::from_secs(35)))?;
                    stream.set_nodelay(true)?;
                    let wire = Self(BufReader::new(Io::Socket(stream)));
                    return if ep.tls == Tls::Implicit {
                        wire.upgrade(login)
                    } else {
                        Ok(wire)
                    };
                }
                Err(e) => last = e,
            }
        }
        Err(last).context("无法连接邮件服务器，请检查服务器、端口与网络")
    }
    pub fn upgrade(self, login: &Login<'_>) -> Result<Self> {
        // Reject pipelined plaintext after the STARTTLS acknowledgement.
        ensure!(self.0.buffer().is_empty(), "加密升级前收到多余的明文响应");
        let Io::Socket(mut socket) = self.0.into_inner() else {
            bail!("连接已加密")
        };
        let name = ServerName::try_from(login.endpoint.host.clone()).context("证书主机名不合法")?;
        let mut client = ClientConnection::new(login.tls.clone(), name)?;
        while client.is_handshaking() {
            client
                .complete_io(&mut socket)
                .context("TLS 握手失败，请核对域名、证书和加密方式")?;
        }
        Ok(Self(BufReader::with_capacity(
            32 * 1024,
            Io::Secure(Box::new(StreamOwned::new(client, socket))),
        )))
    }
    pub fn secure(&self) -> Result<()> {
        ensure!(
            matches!(self.0.get_ref(), Io::Secure(_)),
            "拒绝在未加密连接上认证或传输邮件"
        );
        Ok(())
    }
    pub fn command(&mut self, line: &str) -> Result<()> {
        ensure!(
            line.len() <= 64 * 1024 && !line.contains(['\r', '\n', '\0']),
            "命令过长或包含控制字符"
        );
        if self.secure().is_err() {
            ensure!(
                matches!(
                    line,
                    "EHLO [127.0.0.1]" | "STARTTLS" | "STLS" | "M0 STARTTLS"
                ),
                "加密升级前禁止发送登录信息"
            );
        }
        let socket = self.0.get_mut();
        let mut data = Vec::with_capacity(line.len() + 2);
        data.extend_from_slice(line.as_bytes());
        data.extend_from_slice(b"\r\n");
        socket.write_all(&data).context("邮件服务器连接中断")?;
        socket.flush().context("邮件服务器连接已关闭")
    }
    pub fn write(&mut self, data: &[u8]) -> Result<()> {
        self.secure()?;
        self.0.get_mut().write_all(data).context("邮件上传中断")?;
        self.0.get_mut().flush().context("邮件上传中断")
    }
    pub fn read_bytes(&mut self, max: usize) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        loop {
            let part = self.0.fill_buf().context("等待邮件服务器响应失败")?;
            if part.is_empty() {
                return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
                    .context("邮件服务器提前断开连接");
            }
            let line = part.iter().position(|b| *b == b'\n');
            let len = line.map_or(part.len(), |n| n + 1);
            ensure!(buf.len().saturating_add(len) <= max, "服务器响应行超过限制");
            buf.extend_from_slice(&part[..len]);
            self.0.consume(len);
            if line.is_some() {
                ensure!(buf.ends_with(b"\r\n"), "邮件服务器行结束符不正确");
                buf.truncate(buf.len() - 2);
                return Ok(buf);
            }
        }
    }
    pub fn line(&mut self) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.read_bytes(64 * 1024)?).into_owned())
    }
    pub fn literal(&mut self, len: usize) -> Result<Vec<u8>> {
        self.secure()?;
        ensure!(len <= crate::mime::MAIL_LIMIT, "邮件内容超过 64 MiB 限制");
        let mut data = vec![0; len];
        self.0.read_exact(&mut data).context("邮件内容未下载完整")?;
        Ok(data)
    }
    pub fn search_line(&mut self) -> Result<String> {
        self.secure()?;
        Ok(String::from_utf8_lossy(&self.read_bytes(32 * 1024 * 1024)?).into_owned())
    }
}

pub(super) fn is_offline(e: &anyhow::Error) -> bool {
    use std::io::ErrorKind;
    e.downcast_ref::<std::io::Error>().is_some_and(|v| {
        matches!(
            v.kind(),
            ErrorKind::ConnectionRefused
                | ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::NotConnected
                | ErrorKind::HostUnreachable
                | ErrorKind::NetworkUnreachable
                | ErrorKind::NetworkDown
                | ErrorKind::AddrNotAvailable
                | ErrorKind::TimedOut
                | ErrorKind::WouldBlock
                | ErrorKind::UnexpectedEof
                | ErrorKind::BrokenPipe
        )
    }) || e
        .downcast_ref::<crate::native::TransportFailure>()
        .is_some_and(|v| v.offline())
}
