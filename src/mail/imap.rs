//! IMAP4rev1/2. Never use sequence numbers to identify or change a message.
use super::{
    Tls,
    wire::{Login, Wire},
};
use crate::mime;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Folder {
    /// Retain the exact server encoding for SELECT, MOVE and APPEND.
    pub name: String,
    pub title: String,
    pub role: String,
}
impl Folder {
    pub fn custom(&self) -> bool {
        self.role.starts_with("imap-folder:")
    }
}
#[derive(Default, Debug)]
pub(super) struct Mailbox {
    pub validity: u32,
    pub count: u32,
    pub modseq: u64,
    pub writable: bool,
}
#[derive(Default, Debug, Clone, Copy)]
pub(super) struct Meta {
    pub uid: u32,
    pub bytes: usize,
    pub seen: bool,
    pub star: bool,
    pub deleted: bool,
    pub draft: bool,
}
impl Meta {
    pub fn state(self) -> u8 {
        u8::from(self.seen) | (u8::from(self.star) << 1) | (u8::from(self.draft) << 2)
    }
}
struct Record {
    line: String,
    data: Option<Vec<u8>>,
}
fn fetch_tokens(input: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
        } else if b == b'(' || b == b')' {
            out.push(&input[i..i + 1]);
            i += 1;
        } else {
            let start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && bytes[i] != b'('
                && bytes[i] != b')'
            {
                i += 1;
            }
            out.push(&input[start..i]);
        }
    }
    out
}
impl Record {
    fn words(&self) -> impl Iterator<Item = &str> {
        self.line.split_ascii_whitespace()
    }
    fn fetch(&self) -> bool {
        let mut w = self.words();
        w.next() == Some("*")
            && w.next().is_some_and(|v| v.parse::<u32>().is_ok())
            && w.next().is_some_and(|v| v.eq_ignore_ascii_case("FETCH"))
    }
    fn meta(&self) -> Result<Option<Meta>> {
        if !self.fetch() {
            return Ok(None);
        }
        let up = self.line.to_ascii_uppercase();
        let Some((_, fields)) = up.split_once('(') else {
            bail!("IMAP 邮件属性缺失")
        };
        let inner = fields
            .trim_end()
            .strip_suffix(')')
            .context("IMAP 邮件属性不完整")?;
        let mut flags = None;
        let mut bytes = 0;
        let mut uid = None;
        let mut items = fetch_tokens(inner).into_iter();
        while let Some(key) = items.next() {
            match key {
                "UID" => {
                    let value = items
                        .next()
                        .and_then(|s| s.parse::<u32>().ok())
                        .filter(|n| *n > 0)
                        .context("IMAP UID 无效")?;
                    ensure!(uid.replace(value).is_none(), "IMAP UID 重复");
                }
                "RFC822.SIZE" => {
                    bytes = items
                        .next()
                        .and_then(|v| v.parse().ok())
                        .context("IMAP 邮件大小异常")?
                }
                "FLAGS" => {
                    ensure!(items.next() == Some("("), "IMAP 标志不完整");
                    let mut values = BTreeSet::new();
                    loop {
                        let value = items.next().context("IMAP 标志不完整")?;
                        if value == ")" {
                            break;
                        }
                        values.insert(value);
                    }
                    flags = Some(values)
                }
                _ => {}
            }
        }
        let Some(uid) = uid else { return Ok(None) }; // Unsolicited flag update, by sequence number.
        let Some(flags) = flags else { return Ok(None) };
        Ok(Some(Meta {
            uid,
            bytes,
            seen: flags.contains("\\SEEN"),
            star: flags.contains("\\FLAGGED"),
            deleted: flags.contains("\\DELETED"),
            draft: flags.contains("\\DRAFT"),
        }))
    }
}
fn quoted(s: &str) -> Result<String> {
    ensure!(
        super::profiles::safe(s) && s.len() <= 4096,
        "IMAP 参数不合法"
    );
    Ok(format!(
        "\"{}\"",
        s.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}
fn string(input: &str) -> Result<(String, &str)> {
    let input = input.trim_start();
    if let Some(v) = input.strip_prefix('"') {
        let mut buf = String::new();
        let mut escaped = false;
        for (offset, c) in v.char_indices() {
            if escaped {
                buf.push(c);
                escaped = false
            } else if c == '\\' {
                escaped = true
            } else if c == '"' {
                return Ok((buf, &v[offset + 1..]));
            } else {
                buf.push(c)
            }
        }
        bail!("文件夹名称引号未闭合");
    }
    let (name, rest) = input.split_once(' ').unwrap_or((input, ""));
    Ok((name.to_string(), rest))
}
fn decode_name(raw: &str) -> String {
    let mut rest = raw;
    let mut output = String::new();
    while let Some((before, after)) = rest.split_once('&') {
        let Some((encoded, next)) = after.split_once('-') else {
            break;
        };
        output.push_str(before);
        if encoded.is_empty() {
            output.push('&')
        } else {
            let Ok(bytes) = STANDARD_NO_PAD.decode(encoded.replace(',', "/")) else {
                return raw.to_owned();
            };
            if bytes.len() % 2 != 0 {
                return raw.to_owned();
            }
            let chars = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_be_bytes)
                .collect::<Vec<_>>();
            let Ok(decoded) = String::from_utf16(&chars) else {
                return raw.to_owned();
            };
            output.push_str(&decoded);
        }
        rest = next;
    }
    output.push_str(rest);
    output
}
fn role(flags: &str, name: &str, title: &str) -> String {
    if name.eq_ignore_ascii_case("INBOX") {
        return "INBOX".into();
    }
    for attr in flags.split_ascii_whitespace() {
        match attr.to_ascii_uppercase().as_str() {
            "\\SENT" => return "SENT".into(),
            "\\JUNK" => return "SPAM".into(),
            "\\DRAFTS" => return "DRAFT".into(),
            "\\TRASH" => return "TRASH".into(),
            "\\ARCHIVE" => return "ARCHIVE".into(),
            "\\ALL" => return "ALL".into(),
            "\\FLAGGED" => return "STARRED".into(),
            "\\IMPORTANT" => return "IMPORTANT".into(),
            _ => {}
        }
    }
    let lower = title.to_lowercase();
    match lower
        .strip_prefix("inbox/")
        .or_else(|| lower.strip_prefix("[gmail]/"))
        .unwrap_or(&lower)
    {
        "sent" | "sent mail" | "sent messages" | "sent items" | "已发送" | "已发送邮件"
        | "已發送" | "发件箱" => "SENT",
        "trash" | "deleted" | "deleted items" | "deleted messages" | "bin" | "已删除"
        | "已删除邮件" | "已刪除" | "废纸篓" | "回收站" => "TRASH",
        "junk" | "junk email" | "junk e-mail" | "spam" | "垃圾邮件" | "垃圾箱" | "垃圾郵件" => {
            "SPAM"
        }
        "draft" | "drafts" | "草稿" | "草稿箱" => "DRAFT",
        "archive" | "archives" | "归档" | "归档邮件" => "ARCHIVE",
        "all mail" | "所有邮件" => "ALL",
        _ => return format!("imap-folder:{:x}", Sha256::digest(name.as_bytes())),
    }
    .to_owned()
}
fn folder(record: Record) -> Result<Option<Folder>> {
    let line = &record.line;
    if !line
        .get(..7)
        .is_some_and(|v| v.eq_ignore_ascii_case("* LIST "))
    {
        return Ok(None);
    }
    let (attrs, fields) = line[7..]
        .trim_start()
        .strip_prefix('(')
        .and_then(|s| s.split_once(')'))
        .context("IMAP LIST 格式不正确")?;
    if attrs
        .split_ascii_whitespace()
        .any(|v| v.eq_ignore_ascii_case("\\NOSELECT") || v.eq_ignore_ascii_case("\\NONEXISTENT"))
    {
        return Ok(None);
    }
    let (separator, rest) = string(fields)?;
    let mut name = if let Some(data) = record.data {
        String::from_utf8(data).context("文件夹名称编码不合法")?
    } else {
        string(rest)?.0
    };
    if name.is_empty() {
        return Ok(None);
    }
    quoted(&name)?;
    if name.eq_ignore_ascii_case("inbox") {
        name = "INBOX".into()
    }
    let mut title = decode_name(&name);
    if separator != "NIL" && !separator.is_empty() {
        title = title.replace(&separator, "/");
    }
    ensure!(super::profiles::safe(&title), "文件夹名称无效");
    Ok(Some(Folder {
        role: role(attrs, &name, &title),
        name,
        title,
    }))
}
/// UID SEARCH in IMAP4rev2 returns ESEARCH. Never accept a sequence-number
/// set, a foreign command's result, or an incomplete range as proof of removal.
pub(super) fn esearch<'a>(
    mut fields: impl Iterator<Item = &'a str>,
    tag: &str,
) -> Result<BTreeSet<u32>> {
    let mut key = fields.next().context("IMAP ESEARCH 缺少 UID 标识")?;
    if key.eq_ignore_ascii_case("(TAG") {
        let value = fields
            .next()
            .and_then(|t| t.strip_suffix(')'))
            .context("IMAP 查询标识缺失")?;
        ensure!(
            value.strip_prefix('"').and_then(|t| t.strip_suffix('"')) == Some(tag),
            "IMAP 查询标识不匹配"
        );
        key = fields.next().context("IMAP ESEARCH 缺少 UID 标识")?;
    }
    ensure!(key.eq_ignore_ascii_case("UID"), "IMAP 未返回稳定的 UID");
    let mut ids = BTreeSet::new();
    let mut count = None;
    let mut all = false;
    let mut extrema = false;
    while let Some(key) = fields.next() {
        let value = fields.next().context("IMAP ESEARCH 结果不完整")?;
        match key.to_ascii_uppercase().as_str() {
            "COUNT" => ensure!(
                count.replace(value.parse::<usize>()?).is_none(),
                "IMAP 计数重复"
            ),
            "MIN" | "MAX" => {
                ensure!(value.parse::<u32>()? > 0, "IMAP 编号无效");
                extrema = true;
            }
            "MODSEQ" => {
                value.parse::<u64>()?;
            }
            "ALL" => {
                ensure!(!all, "IMAP ESEARCH 集合重复");
                all = true;
                for span in value.split(',') {
                    let (a, b) = span.split_once(':').unwrap_or((span, span));
                    let (a, b) = (a.parse::<u32>()?, b.parse::<u32>()?);
                    let (lo, hi) = (a.min(b), a.max(b));
                    ensure!(
                        lo > 0 && ((hi - lo) as usize) < 2_000_000 - ids.len(),
                        "IMAP UID 范围越界"
                    );
                    for id in lo..=hi {
                        ensure!(ids.insert(id), "IMAP UID 重复");
                    }
                }
            }
            _ => bail!("不完整的 IMAP ESEARCH 查询结果"),
        }
    }
    ensure!(
        (!extrema || all) && count.is_none_or(|n| n == ids.len()),
        "IMAP 查询结果数量不匹配"
    );
    Ok(ids)
}

pub(super) struct Imap {
    w: Wire,
    serial: u32,
    caps: BTreeSet<String>,
    pub(super) netease: bool,
}
impl Imap {
    fn record(&mut self) -> Result<Record> {
        let mut line = self.w.search_line()?;
        let mut data = None;
        if line.starts_with("* ")
            && line.ends_with('}')
            && let Some((prefix, size)) = line[..line.len() - 1].rsplit_once('{')
            && let Ok(len) = size.trim_end_matches('+').parse::<usize>()
        {
            let header = prefix.to_ascii_uppercase();
            ensure!(
                header.starts_with("* LIST ") || header.contains(" FETCH "),
                "意外的 IMAP 数据块"
            );
            ensure!(
                !header.starts_with("* LIST ") || len <= 4096,
                "文件夹名称过长"
            );
            data = Some(self.w.literal(len)?);
            let tail = self.w.line()?;
            ensure!(!tail.ends_with('}'), "意外的多段 IMAP 字面量");
            line.push(' ');
            line.push_str(&tail);
        }
        Ok(Record { line, data })
    }
    fn exchange(
        &mut self,
        cmd: &str,
        input: Option<&[u8]>,
        mut handle: impl FnMut(Record) -> Result<()>,
    ) -> Result<bool> {
        self.serial = self.serial.checked_add(1).context("IMAP 命令超出限制")?;
        let tag = format!("M{}", self.serial);
        self.w.command(&format!("{tag} {cmd}"))?;
        let mut continued = 0;
        let mut total = 0;
        loop {
            total += 1;
            ensure!(total <= 2_100_000, "IMAP 响应条数超过限制");
            let r = self.record()?;
            let word = r.words().next().context("空的 IMAP 响应")?;
            if word == tag {
                let status = r.words().nth(1).context("缺少 IMAP 状态")?;
                if status.eq_ignore_ascii_case("OK") {
                    ensure!(
                        input.is_none() || continued > 0,
                        "IMAP 服务跳过了认证或上传"
                    );
                    handle(r)?;
                    return Ok(true);
                }
                ensure!(
                    status.eq_ignore_ascii_case("NO") || status.eq_ignore_ascii_case("BAD"),
                    "无效的 IMAP 结束状态"
                );
                return Ok(false);
            }
            match word {
                "*" => {
                    ensure!(
                        !r.words()
                            .nth(1)
                            .is_some_and(|v| v.eq_ignore_ascii_case("BYE")),
                        "IMAP 服务器已断开"
                    );
                    handle(r)?
                }
                "+" => {
                    continued += 1;
                    if continued == 1
                        && let Some(payload) = input
                    {
                        self.w.write(payload)?;
                        self.w.write(b"\r\n")?;
                    } else {
                        ensure!(
                            cmd.starts_with("AUTHENTICATE ") && continued <= 2,
                            "IMAP 意外的继续请求"
                        );
                        self.w.command("")?;
                    }
                }
                _ => bail!("IMAP 响应标识不匹配"),
            }
        }
    }
    fn command(&mut self, cmd: &str, handle: impl FnMut(Record) -> Result<()>) -> Result<()> {
        ensure!(self.exchange(cmd, None, handle)?, "IMAP 服务器拒绝操作");
        Ok(())
    }
    fn capability(&mut self) -> Result<()> {
        let mut caps = BTreeSet::new();
        self.command("CAPABILITY", |r| {
            if r.words()
                .nth(1)
                .is_some_and(|s| s.eq_ignore_ascii_case("CAPABILITY"))
            {
                caps.extend(r.words().skip(2).map(str::to_ascii_uppercase));
            }
            Ok(())
        })?;
        ensure!(!caps.is_empty(), "没有收到 IMAP 能力列表");
        self.caps = caps;
        Ok(())
    }
    pub fn login(l: &Login<'_>) -> Result<Self> {
        let mut w = Wire::connect(l)?;
        let greeting = w.line()?;
        ensure!(
            greeting
                .get(..4)
                .is_some_and(|s| s.eq_ignore_ascii_case("* OK")),
            "IMAP 连接未就绪"
        );
        if l.endpoint.tls == Tls::StartTls {
            w.command("M0 STARTTLS")?;
            let answer = w.line()?;
            let mut fields = answer.split_ascii_whitespace();
            ensure!(
                fields.next() == Some("M0")
                    && fields.next().is_some_and(|v| v.eq_ignore_ascii_case("OK")),
                "IMAP 服务拒绝 STARTTLS，已停止连接"
            );
            w = w.upgrade(l)?;
        }
        w.secure()?;
        let mut s = Self {
            w,
            serial: 0,
            caps: BTreeSet::new(),
            netease: l.endpoint.netease(),
        };
        s.capability()?;
        let logged = if l.oauth() || s.caps.contains("AUTH=PLAIN") {
            let method = if l.oauth() { "XOAUTH2" } else { "PLAIN" };
            ensure!(
                s.caps.contains(&format!("AUTH={method}")),
                "IMAP 服务未提供所选认证方式"
            );
            let encoded = l.sasl();
            let cmd = format!("AUTHENTICATE {method}");
            if s.caps.contains("SASL-IR") {
                s.exchange(&format!("{cmd} {encoded}"), None, |_| Ok(()))?
            } else {
                s.exchange(&cmd, Some(encoded.as_bytes()), |_| Ok(()))?
            }
        } else {
            ensure!(
                !s.caps.contains("LOGINDISABLED"),
                "服务器已禁止 IMAP 密码登录"
            );
            s.exchange(
                &format!("LOGIN {} {}", quoted(&l.endpoint.login)?, quoted(l.secret)?),
                None,
                |_| Ok(()),
            )?
        };
        ensure!(logged, "IMAP 登录失败，请检查用户名、协议开关和授权信息");
        s.capability()?;
        if l.endpoint.netease() {
            // Some NetEase servers require a client ID before selecting a mailbox.
            let _ = s.exchange(
                concat!(
                    "ID (\"name\" \"MailGull\" \"version\" \"",
                    env!("CARGO_PKG_VERSION"),
                    "\" \"os\" \"macOS\")"
                ),
                None,
                |_| Ok(()),
            )?;
        }
        Ok(s)
    }
    pub fn quit(mut self) {
        let _ = self
            .w
            .command(&format!("M{} LOGOUT", self.serial.saturating_add(1)));
    }
    pub fn folders(&mut self) -> Result<Vec<Folder>> {
        let mut items = BTreeMap::new();
        self.command("LIST \"\" \"*\"", |r| {
            if let Some(f) = folder(r)? {
                ensure!(items.len() < 4096, "IMAP 文件夹数量超过限制");
                items.insert(f.name.clone(), f);
            }
            Ok(())
        })?;
        ensure!(
            !items.is_empty(),
            "服务器未返回可读的 IMAP 文件夹，已保留本机缓存"
        );
        // Some IMAP4rev1 servers expose translated special-use folders only
        // to an extended LIST. An unsupported extension must not hide INBOX.
        if self.caps.contains("SPECIAL-USE") {
            let mut special = Vec::new();
            if self.exchange("LIST (SPECIAL-USE) \"\" \"*\"", None, |r| {
                if let Some(f) = folder(r)?
                    && !f.custom()
                    && items.contains_key(&f.name)
                {
                    ensure!(special.len() < 4096, "IMAP 特殊文件夹过多");
                    special.push(f);
                }
                Ok(())
            })? {
                for f in special {
                    items.insert(f.name.clone(), f);
                }
            }
        }
        items.entry("INBOX".into()).or_insert_with(|| Folder {
            name: "INBOX".into(),
            title: "INBOX".into(),
            role: "INBOX".into(),
        });
        let mut result: Vec<_> = items.into_values().collect();
        result.sort_by_key(|f| match f.role.as_str() {
            "INBOX" => 0,
            "SENT" => 1,
            "ALL" => 3,
            _ => 2,
        });
        Ok(result)
    }
    pub fn select(&mut self, name: &str, readonly: bool) -> Result<Mailbox> {
        let cmd = format!(
            "{} {}",
            if readonly { "EXAMINE" } else { "SELECT" },
            quoted(name)?
        );
        let mut condstore = self.caps.contains("CONDSTORE");
        loop {
            let mut validity = None;
            let mut count = None;
            let mut modseq = 0;
            let mut writable = !readonly;
            let ok = self.exchange(
                &format!("{cmd}{}", if condstore { " (CONDSTORE)" } else { "" }),
                None,
                |r| {
                    let text = r.line.to_ascii_uppercase();
                    let mut fields = text.split_ascii_whitespace();
                    if fields.next() == Some("*") {
                        let n = fields.next();
                        if fields.next() == Some("EXISTS") {
                            count = n.and_then(|n| n.parse::<u32>().ok());
                        }
                    }
                    if let Some(code) = text
                        .split_once(" OK [")
                        .and_then(|(_, s)| s.split_once(']'))
                        .map(|(s, _)| s)
                    {
                        if code == "READ-ONLY" {
                            writable = false
                        }
                        if let Some(v) = code.strip_prefix("UIDVALIDITY ") {
                            validity = v.parse::<u32>().ok()
                        }
                        if let Some(v) = code.strip_prefix("HIGHESTMODSEQ ") {
                            modseq = v.parse::<u64>().unwrap_or(0)
                        }
                    }
                    Ok(())
                },
            )?;
            if !ok && condstore {
                condstore = false;
                continue;
            }
            ensure!(ok, "无法打开 IMAP 文件夹，请检查访问权限");
            return Ok(Mailbox {
                validity: validity
                    .filter(|v| *v > 0)
                    .context("服务器未提供 UIDVALIDITY，未改动本机邮件")?,
                count: count
                    .filter(|n| *n <= 2_000_000)
                    .context("IMAP 文件夹数量无效")?,
                modseq: if condstore { modseq } else { 0 },
                writable,
            });
        }
    }
    fn search(&mut self, expr: &str) -> Result<BTreeSet<u32>> {
        let mut set = BTreeSet::new();
        let mut seen = false;
        let tag = format!(
            "M{}",
            self.serial.checked_add(1).context("IMAP 命令超出限制")?
        );
        self.command(&format!("UID SEARCH {expr}"), |r| {
            let mut fields = r.words();
            if fields.next() != Some("*") {
                return Ok(());
            }
            let kind = fields.next().unwrap_or_default();
            if kind.eq_ignore_ascii_case("ESEARCH") {
                ensure!(!seen, "IMAP 查询响应重复");
                set = esearch(fields, &tag)?;
                seen = true;
            } else if kind.eq_ignore_ascii_case("SEARCH") {
                ensure!(!seen, "IMAP 查询响应重复");
                seen = true;
                for item in fields {
                    let id = item.parse::<u32>().context("IMAP SEARCH 编号异常")?;
                    ensure!(
                        id != 0 && set.insert(id) && set.len() <= 2_000_000,
                        "IMAP SEARCH 编号重复或越界"
                    );
                }
            }
            Ok(())
        })?;
        ensure!(seen, "IMAP 未返回查询结果");
        Ok(set)
    }
    pub fn find(&mut self, mid: &str) -> Result<BTreeSet<u32>> {
        ensure!(mime::validate_address(mid), "邮件编号异常");
        self.search(&format!(
            "HEADER Message-ID {}",
            quoted(&format!("<{mid}>"))?
        ))
    }
    pub fn metadata(
        &mut self,
        mailbox: &Mailbox,
        previous: u64,
        known: &BTreeMap<u32, u8>,
    ) -> Result<BTreeMap<u32, Meta>> {
        if mailbox.count == 0 {
            return Ok(BTreeMap::new());
        }
        let mut result = BTreeMap::new();
        if previous > 0 && mailbox.modseq >= previous && !known.is_empty() {
            let all = self.search("ALL")?;
            ensure!(
                all.len() == mailbox.count as usize,
                "IMAP 邮件数量发生变化，稍后继续同步"
            );
            for (&uid, &state) in known {
                if all.contains(&uid) {
                    result.insert(
                        uid,
                        Meta {
                            uid,
                            seen: state & 1 != 0,
                            star: state & 2 != 0,
                            draft: state & 4 != 0,
                            ..Meta::default()
                        },
                    );
                }
            }
            if mailbox.modseq == previous && result.len() == all.len() {
                return Ok(result);
            }
            let ok = self.exchange(
                &format!("UID FETCH 1:* (UID FLAGS RFC822.SIZE) (CHANGEDSINCE {previous})"),
                None,
                |r| {
                    if let Some(meta) = r.meta()?
                        && all.contains(&meta.uid)
                    {
                        result.insert(meta.uid, meta);
                    }
                    Ok(())
                },
            )?;
            if ok && result.len() == all.len() {
                return Ok(result);
            }
            result.clear();
        }
        let mut expected = mailbox.count;
        self.command("UID FETCH 1:* (UID FLAGS RFC822.SIZE)", |r| {
            let mut fields = r.words();
            if fields.next() == Some("*")
                && let Some(n) = fields.next().and_then(|v| v.parse::<u32>().ok())
            {
                match fields.next() {
                    Some(kind) if kind.eq_ignore_ascii_case("EXISTS") => expected = n,
                    Some(kind) if kind.eq_ignore_ascii_case("EXPUNGE") => {
                        expected = expected.saturating_sub(1);
                    }
                    _ => {}
                }
            }
            if let Some(meta) = r.meta()? {
                ensure!(result.len() < 2_000_000, "IMAP 邮件数量超过限制");
                result.insert(meta.uid, meta);
            }
            Ok(())
        })?;
        if result.len() != expected as usize {
            ensure!(
                !result.is_empty() || self.netease,
                "IMAP 元数据不完整（期望 {expected}，实际 0），保留上次同步记录"
            );
            let actual = self.search("ALL")?;
            let missing: Vec<u32> = actual
                .iter()
                .copied()
                .filter(|uid| !result.contains_key(uid))
                .collect();
            if !missing.is_empty() && missing.len() <= 64 {
                let list = missing
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                self.command(&format!("UID FETCH {list} (UID FLAGS RFC822.SIZE)"), |r| {
                    if let Some(meta) = r.meta()? {
                        result.insert(meta.uid, meta);
                    }
                    Ok(())
                })?;
            }
            result.retain(|uid, _| actual.contains(uid));
            ensure!(
                result.len() == actual.len(),
                "IMAP 元数据不完整（期望 {}，实际 {}），保留上次同步记录",
                actual.len(),
                result.len()
            );
        }
        Ok(result)
    }
    pub fn bodies(
        &mut self,
        uids: &[u32],
        mut consume: impl FnMut(Meta, Vec<u8>) -> Result<()>,
    ) -> Result<()> {
        ensure!(!uids.is_empty() && uids.len() <= 64, "下载批次大小不正确");
        let mut pending = uids.iter().copied().collect::<BTreeSet<u32>>();
        let list = uids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        self.command(
            &format!("UID FETCH {list} (UID FLAGS BODY.PEEK[])"),
            |mut r| {
                if let Some(data) = r.data.take() {
                    let meta = r.meta()?.context("下载的邮件缺少唯一编号或标志")?;
                    ensure!(pending.remove(&meta.uid), "下载的邮件与请求编号不匹配");
                    consume(meta, data)?;
                }
                Ok(())
            },
        )?;
        ensure!(pending.is_empty(), "IMAP 未返回全部邮件，下次将从断点继续");
        Ok(())
    }
    pub fn flags(&mut self, uid: u32, seen: Option<bool>, flagged: Option<bool>) -> Result<()> {
        for (name, op) in [("\\Seen", seen), ("\\Flagged", flagged)] {
            if let Some(value) = op {
                let sign = if value { "+" } else { "-" };
                self.command(
                    &format!("UID STORE {uid} {sign}FLAGS.SILENT ({name})"),
                    |_| Ok(()),
                )?;
            }
        }
        Ok(())
    }
    pub fn can_move(&self) -> bool {
        self.caps.contains("MOVE") || self.caps.contains("IMAP4REV2")
    }
    pub fn move_mail(&mut self, uid: u32, destination: &str) -> Result<Option<(u32, u32)>> {
        ensure!(self.can_move(), "服务器不支持 IMAP MOVE");
        let mut assigned = None;
        self.command(&format!("UID MOVE {uid} {}", quoted(destination)?), |r| {
            // RFC 6851 allows both untagged and tagged COPYUID responses.
            let line = r.line.to_ascii_uppercase();
            if let Some((_, code)) = line.split_once(" OK [COPYUID ")
                && let Some((fields, _)) = code.split_once(']')
            {
                let mut ids = fields.split_ascii_whitespace().map(|v| v.parse::<u32>());
                if let (Some(Ok(epoch)), Some(Ok(old)), Some(Ok(new)), None) =
                    (ids.next(), ids.next(), ids.next(), ids.next())
                    && old == uid
                    && epoch > 0
                    && new > 0
                {
                    assigned = Some((epoch, new));
                }
            }
            Ok(())
        })?;
        Ok(assigned)
    }
    pub fn append(&mut self, destination: &str, data: &[u8]) -> Result<()> {
        ensure!(data.len() <= mime::MAIL_LIMIT, "副本超过 64 MiB");
        let command = format!(
            "APPEND {} (\\Seen) {{{}}}",
            quoted(destination)?,
            data.len()
        );
        ensure!(
            self.exchange(&command, Some(data), |_| Ok(()))?,
            "服务器拒绝保存已发送副本"
        );
        Ok(())
    }
}
