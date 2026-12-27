use super::{
    Tls,
    wire::{Login, Wire},
};
use crate::{mime, model::Draft};
use anyhow::{Context, Result, bail, ensure};

struct Reply {
    code: u16,
    lines: Vec<String>,
}
impl Reply {
    fn expect(&self, accepted: &[u16], operation: &str) -> Result<()> {
        if accepted.contains(&self.code) {
            return Ok(());
        }
        // Protocol text can contain addresses, OAuth error blobs or reflected credentials.
        if self.code / 100 == 4 {
            return Err(anyhow::Error::new(Temporary(self.code)))
                .context(format!("SMTP {operation}暂时失败（{}）", self.code));
        }
        bail!("SMTP {operation}失败（{}）", self.code)
    }
    fn option(&self, name: &str) -> Option<&str> {
        self.lines.iter().find_map(|l| {
            let (key, value) = l.split_once([' ', '=']).unwrap_or((l, ""));
            key.eq_ignore_ascii_case(name).then_some(value.trim())
        })
    }
    fn allows(&self, mechanism: &str) -> bool {
        self.lines.iter().any(|l| {
            l.split_once([' ', '=']).is_some_and(|(k, v)| {
                k.eq_ignore_ascii_case("AUTH")
                    && v.split_ascii_whitespace()
                        .any(|m| m.eq_ignore_ascii_case(mechanism))
            })
        })
    }
}
#[derive(Debug)]
pub(super) struct Temporary(u16);
impl std::fmt::Display for Temporary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SMTP 暂时拒绝请求（{}）", self.0)
    }
}
impl std::error::Error for Temporary {}
fn reply(w: &mut Wire) -> Result<Reply> {
    let mut lines = Vec::new();
    let mut code = None;
    let mut bytes = 0;
    loop {
        let line = w.line()?;
        bytes += line.len();
        ensure!(lines.len() < 200 && bytes <= 128 * 1024, "SMTP 响应过长");
        let status = line
            .get(..3)
            .and_then(|v| v.parse::<u16>().ok())
            .filter(|n| (200..600).contains(n))
            .context("SMTP 响应格式异常")?;
        ensure!(code.get_or_insert(status) == &status, "SMTP 响应码不一致");
        let sep = line.as_bytes().get(3);
        ensure!(
            matches!(sep, None | Some(b'-' | b' ')),
            "SMTP 状态行格式异常"
        );
        lines.push(line.get(4..).unwrap_or("").to_owned());
        if sep != Some(&b'-') {
            return Ok(Reply {
                code: status,
                lines,
            });
        }
    }
}
fn send(w: &mut Wire, command: &str) -> Result<Reply> {
    w.command(command)?;
    reply(w)
}
fn ehlo(w: &mut Wire) -> Result<Reply> {
    let response = send(w, "EHLO [127.0.0.1]")?;
    response.expect(&[250], "协商")?;
    Ok(response)
}

pub(super) struct Smtp {
    w: Wire,
    caps: Reply,
}
impl Smtp {
    pub fn login(login: &Login<'_>) -> Result<Self> {
        let mut w = Wire::connect(login)?;
        reply(&mut w)?.expect(&[220], "连接")?;
        let mut caps = ehlo(&mut w)?;
        if login.endpoint.tls == Tls::StartTls {
            ensure!(
                caps.option("STARTTLS").is_some(),
                "SMTP 服务未提供 STARTTLS，已停止连接"
            );
            send(&mut w, "STARTTLS")?.expect(&[220], "升级加密")?;
            w = w.upgrade(login)?;
            caps = ehlo(&mut w)?;
        }
        w.secure()?;
        let response = if login.oauth() {
            ensure!(
                caps.allows("XOAUTH2"),
                "SMTP 未启用 OAuth，请检查 SMTP AUTH 权限"
            );
            let first = send(&mut w, &format!("AUTH XOAUTH2 {}", login.sasl()))?;
            if first.code == 334 {
                send(&mut w, "")?
            } else {
                first
            }
        } else if caps.allows("PLAIN") {
            let first = send(&mut w, &format!("AUTH PLAIN {}", login.sasl()))?;
            if first.code == 334 {
                send(&mut w, &login.sasl())?
            } else {
                first
            }
        } else {
            ensure!(caps.allows("LOGIN"), "服务器没有提供可用的 SMTP 登录方式");
            send(&mut w, "AUTH LOGIN")?.expect(&[334], "登录")?;
            send(&mut w, &login.user64())?.expect(&[334], "登录")?;
            send(&mut w, &login.password64())?
        };
        response.expect(&[235], "认证，请检查登录名、授权码和 SMTP 权限")?;
        Ok(Self { w, caps })
    }
    pub fn quit(mut self) {
        let _ = self.w.command("QUIT");
    }
    /// The caller must never schedule an automatic retry past the DATA terminator
    /// unless the server explicitly rejects the transaction.
    pub fn deliver(
        &mut self,
        from: &str,
        draft: &Draft,
        raw: &[u8],
        uncertain: &mut bool,
    ) -> Result<()> {
        ensure!(mime::validate_address(from), "SMTP 发件地址无效");
        let mut recipients = Vec::new();
        for field in [&draft.to, &draft.cc, &draft.bcc] {
            for addr in mime::addresses(field)? {
                if !recipients.contains(&addr) {
                    recipients.push(addr)
                }
            }
        }
        ensure!(
            !recipients.is_empty() && recipients.len() <= 1000,
            "请检查收件人数量"
        );
        let message = transport_copy(raw)?;
        let mut command = format!("MAIL FROM:<{from}>");
        let end = message
            .windows(4)
            .position(|v| v == b"\r\n\r\n")
            .context("缺少正文分隔行")?;
        if !from.is_ascii()
            || recipients.iter().any(|a| !a.is_ascii())
            || !message[..end].is_ascii()
        {
            ensure!(
                self.caps.option("SMTPUTF8").is_some(),
                "服务器不支持国际化邮箱地址"
            );
            command.push_str(" SMTPUTF8");
        }
        if !message[end..].is_ascii() {
            ensure!(
                self.caps.option("8BITMIME").is_some(),
                "服务器不支持本邮件的 8 位编码"
            );
            command.push_str(" BODY=8BITMIME");
        }
        if let Some(max) = self.caps.option("SIZE") {
            if let Ok(max) = max.parse::<usize>() {
                ensure!(
                    max == 0 || message.len() <= max,
                    "邮件超过 SMTP 服务器大小上限"
                );
            }
            command.push_str(&format!(" SIZE={}", message.len()));
        }
        send(&mut self.w, &command)?.expect(&[250], "发件人校验")?;
        for (i, addr) in recipients.iter().enumerate() {
            // All recipients must be accepted before we transmit any message content.
            let answer = send(&mut self.w, &format!("RCPT TO:<{addr}>"))?;
            if let Err(e) = answer.expect(&[250, 251, 252], &format!("第 {} 位收件人校验", i + 1))
            {
                let _ = self.w.command("RSET");
                return Err(e);
            }
        }
        send(&mut self.w, "DATA")?.expect(&[354], "提交正文")?;
        let mut chunk = Vec::with_capacity(65536);
        for line in message.split_inclusive(|b| *b == b'\n') {
            if line.starts_with(b".") {
                chunk.push(b'.')
            }
            chunk.extend_from_slice(line);
            if chunk.len() >= 65536 {
                self.w.write(&chunk)?;
                chunk.clear();
            }
        }
        if !chunk.is_empty() {
            self.w.write(&chunk)?
        }
        *uncertain = true;
        let answer = send(&mut self.w, ".")?;
        if matches!(answer.code / 100, 4 | 5) {
            *uncertain = false
        }
        answer.expect(&[250], "投递")?;
        Ok(())
    }
}

/// Keep blind recipients in the envelope and private local copy only. Remove
/// folded continuation lines as well, before dot-stuffing the SMTP payload.
pub(super) fn transport_copy(raw: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        raw.len() <= mime::MAIL_LIMIT && !raw.contains(&0),
        "SMTP 邮件内容无效"
    );
    let mut out = Vec::with_capacity(raw.len());
    let mut headers = true;
    let mut skip = false;
    for mut line in raw.split_inclusive(|b| *b == b'\n') {
        line = line.strip_suffix(b"\n").unwrap_or(line);
        line = line.strip_suffix(b"\r").unwrap_or(line);
        ensure!(!line.contains(&b'\r'), "邮件包含不完整的换行");
        if headers {
            if line.is_empty() {
                headers = false;
                skip = false;
            } else if !matches!(line.first(), Some(b' ' | b'\t')) {
                let name = line
                    .split(|b| *b == b':')
                    .next()
                    .unwrap_or_default()
                    .trim_ascii();
                skip =
                    name.eq_ignore_ascii_case(b"Bcc") || name.eq_ignore_ascii_case(b"Resent-Bcc");
            }
        }
        if !skip {
            out.extend_from_slice(line);
            out.extend_from_slice(b"\r\n")
        }
    }
    ensure!(!headers, "邮件缺少完整标头");
    Ok(out)
}
