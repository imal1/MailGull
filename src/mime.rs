use crate::{cards, model::*, native, store::Store};
use anyhow::{Context, Result, bail, ensure};
use mail_builder::MessageBuilder;
use mail_parser::{AddressList, MessageParser};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
};

fn names(list: Option<AddressList<'_>>) -> String {
    list.into_iter()
        .flat_map(|a| a.mailboxes())
        .filter_map(|v| {
            let address = v.address()?;
            Some(if let Some(n) = v.name() {
                format!(
                    "{} <{address}>",
                    n.replace([',', '，', ';', '；'], "、")
                        .replace(['\r', '\n'], " ")
                )
            } else {
                address.to_string()
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
}
pub fn safe_name(raw: &str) -> String {
    let name = raw
        .rsplit(['/', '\\', ':'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches('.');
    let clean = name
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .collect::<String>();
    if clean.is_empty() {
        return "附件.bin".into();
    }
    if clean.len() > 228 {
        let suffix = clean
            .rfind('.')
            .map(|i| &clean[i..])
            .filter(|s| s.len() <= 24)
            .unwrap_or("");
        format!(
            "{}{}",
            &clean[..clean.floor_char_boundary(228 - suffix.len())],
            suffix
        )
    } else {
        clean
    }
}
pub(crate) const MAIL_LIMIT: usize = 64 << 20;

pub fn parse(raw: &[u8]) -> Result<Message> {
    ensure!(!raw.is_empty() && raw.len() <= MAIL_LIMIT, "邮件为空或过大");
    let parsed = MessageParser::new()
        .header("X-Gmail-Labels", mail_parser::HeaderForm::Text)
        .parse(raw)
        .context("邮件格式无效")?;
    // The parser also accepts headerless binary data as a body-only message.
    ensure!(
        parsed.headers().iter().any(|h| !h.raw_name().is_empty()),
        "未识别到邮件头"
    );
    let mut headers = BTreeMap::<String, String>::new();
    for item in parsed.headers().iter() {
        let name = item.raw_name().to_ascii_lowercase();
        let value = if name == "x-gmail-labels" {
            item.value()
                .as_text()
                .map(str::to_owned)
                .unwrap_or_else(|| String::from_utf8_lossy(item.raw_value()).into_owned())
        } else {
            String::from_utf8_lossy(item.raw_value())
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        headers
            .entry(name)
            .and_modify(|s| {
                s.push_str(", ");
                s.push_str(&value);
            })
            .or_insert(value);
    }
    let reply = names(parsed.reply_to());
    if !reply.is_empty() {
        headers.insert("reply-to".into(), reply);
    }
    let mut refs = parsed
        .references()
        .map(|r| r.iter().map(String::from).collect::<Vec<_>>())
        .unwrap_or_default();
    if let Some(id) = parsed.in_reply_to().and_then(|v| v.first())
        && !refs.iter().any(|v| v == id)
    {
        refs.push(id.to_string());
    }
    let uid = format!("local:{:x}", Sha256::digest(raw));
    let rfc_id = parsed
        .message_id()
        .unwrap_or_default()
        .trim_matches(['<', '>'])
        .to_string();
    let thread = refs.first().cloned().unwrap_or_else(|| {
        if rfc_id.is_empty() {
            uid.clone()
        } else {
            rfc_id.clone()
        }
    });
    let html = parsed
        .html_body()
        .filter(|p| p.is_content_type("text", "html"))
        .filter_map(|p| p.text())
        .collect::<Vec<_>>()
        .join("\n");
    let text = parsed
        .text_bodies()
        .collect::<Vec<_>>()
        .join("\n")
        .replace("\r\n", "\n");
    let mut parts = vec![];
    let mut amp = String::new();
    let mut events = vec![];
    let mut attachment_text = String::new();
    for part in parsed.root().parts() {
        if part.is_content_type("text", "x-amp-html") {
            if part.decoded_len() <= 512000 && amp.is_empty() {
                amp = String::from_utf8_lossy(&part.decoded()).into_owned();
            }
            continue;
        }
        if part.is_content_type("text", "calendar") && part.decoded_len() <= 512000 {
            events.extend(cards::ical(&String::from_utf8_lossy(&part.decoded())));
        }
        if part.is_multipart()
            || (!part.is_attachment()
                && part.attachment_name().is_none()
                && !(part.is_inline() && part.content_id().is_some()))
        {
            continue;
        }
        let mime = part
            .content_type()
            .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")))
            .unwrap_or_else(|| "application/octet-stream".into());
        let data = part.decoded().into_owned();
        let cid = part
            .content_id()
            .unwrap_or_default()
            .trim_matches(['<', '>'])
            .to_string();
        if attachment_text.len() < 300000 {
            if mime == "text/plain"
                && let Some(content) = part.text_prefix(100000)
            {
                attachment_text.push_str(&content);
                attachment_text.push('\n');
            }
            if mime == "application/pdf"
                && let Some(content) = native::pdf(&data)
            {
                attachment_text.push_str(&content);
                attachment_text.push('\n');
            }
        }
        parts.push(Part {
            name: safe_name(part.attachment_name().unwrap_or("附件.bin")),
            mime,
            size: data.len(),
            data,
            cid,
        });
    }
    let subject = parsed
        .subject()
        .map(|s| compact(s, usize::MAX))
        .unwrap_or_default();
    let mut cards = cards::extract(&html, &subject, &text);
    let from = names(parsed.from());
    cards.extend(events);
    cards.truncate(24);
    for card in &mut cards {
        card.scope(&from, &uid);
    }
    Ok(Message {
        uid,
        thread,
        ts: parsed.date().map_or_else(now, |d| d.to_timestamp()),
        size: raw.len() as u64,
        from,
        to: names(parsed.to()),
        cc: names(parsed.cc()),
        bcc: names(parsed.bcc()),
        subject,
        text,
        html,
        headers,
        parts,
        amp,
        rfc_id,
        references: refs,
        cards,
        attachment_text,
        labels: vec!["INBOX".into(), "UNREAD".into()],
        ..Default::default()
    })
}

fn restore_labels(db: &Store, m: &mut Message) -> Result<()> {
    let Some(labels) = m.headers.get("x-gmail-labels") else {
        return Ok(());
    };
    // Only trust this header on user-selected files. Gmail sync always takes
    // its labels from the authenticated API response.
    m.labels.clear();
    for label in labels
        .split(',')
        .map(|v| v.trim().trim_matches('"'))
        .filter(|v| !v.is_empty())
        .take(100)
    {
        let tag = match label.to_ascii_lowercase().as_str() {
            "inbox" | "收件箱" => "INBOX",
            "sent" | "sent mail" | "已发送" => "SENT",
            "draft" | "drafts" | "草稿" => "DRAFT",
            "spam" | "垃圾邮件" => "SPAM",
            "trash" | "bin" | "已删除邮件" | "回收站" => "TRASH",
            "important" | "重要邮件" => "IMPORTANT",
            "unread" | "未读" => "UNREAD",
            "starred" | "已加星标" => "STARRED",
            "muted" | "已忽略" => "MUTED",
            "category personal" | "category_personal" | "个人" => "CATEGORY_PERSONAL",
            "category social" | "category_social" | "社交" => "CATEGORY_SOCIAL",
            "category promotions" | "category_promotions" | "推广" => "CATEGORY_PROMOTIONS",
            "category updates" | "category_updates" | "更新" => "CATEGORY_UPDATES",
            "category forums" | "category_forums" | "论坛" => "CATEGORY_FORUMS",
            "all mail" | "all" | "archived" | "所有邮件" | "opened" | "read" | "已读" => {
                continue;
            }
            _ => {
                let label = compact(label, 160);
                let id = format!("local:takeout:{:x}", Sha256::digest(label.as_bytes()));
                db.conn
                    .prepare_cached("INSERT OR IGNORE INTO label_defs(uid,name) VALUES(?,?)")?
                    .execute([&id, &label])?;
                m.labels.push(id);
                continue;
            }
        };
        if !m.labels.iter().any(|s| s == tag) {
            m.labels.push(tag.into());
        }
    }
    Ok(())
}

fn flush_import(
    db: &Store,
    group: &mut Vec<Message>,
    index: &mut Option<crate::search::Index>,
) -> Result<usize> {
    if group.is_empty() {
        return Ok(0);
    }
    db.transaction(|db| {
        let mut added = std::collections::HashSet::new();
        for mut m in group.drain(..) {
            if db
                .conn
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM mail WHERE uid=?)")?
                .query_row([&m.uid], |r| r.get::<_, bool>(0))?
            {
                continue;
            }
            restore_labels(db, &mut m)?;
            added.insert(db.upsert(&m)?);
        }
        let settings = db.settings()?;
        if !added.is_empty() && settings.oauth_client_id.is_empty() && !settings.filters.is_empty()
        {
            let ix = index.get_or_insert_with(Default::default);
            // Match all rules against the original message. A move in the
            // first rule must not make a later filter silently miss it.
            let mut work = Vec::new();
            for rule in settings.filters {
                let mut ids = ix.matching_ids(db, &rule.query)?;
                ids.retain(|id| added.contains(id));
                if !ids.is_empty() {
                    work.push((ids, rule.changes));
                }
            }
            for (ids, changes) in work {
                db.modify(&ids, &changes, false)?;
            }
        }
        Ok(added.len())
    })
}

#[derive(Debug, Default, Copy, Clone)]
pub struct ImportStats {
    pub added: usize,
    pub duplicates: usize,
    pub skipped: usize,
}

// A damaged archive can lack separators or even line endings. Keep one
// bounded message in memory, then resynchronize at the next mbox separator.
// An empty slice reports a skipped item, not a request to terminate the batch.
fn read_archive(file: File, mut accept: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    use std::io::{BufRead, Read};
    let mut input = BufReader::with_capacity(65536, file);
    let mut message = Vec::new();
    let mut line = Vec::new();
    let (mut started, mut at_start, mut separator, mut too_large) = (false, true, false, false);
    loop {
        line.clear();
        match input.by_ref().take(65536).read_until(b'\n', &mut line) {
            Err(_) => return accept(&[]),
            Ok(0) => break,
            Ok(_) => {}
        }
        let mut chunk = line.as_slice();
        if at_start {
            separator = line.starts_with(b"From ");
            if separator {
                if started {
                    accept(if too_large { &[] } else { &message })?;
                }
                message.clear();
                started = true;
                too_large = false;
            } else if line.starts_with(b">") {
                // mboxrd escapes any line matching /^>*From / with an extra >.
                let quotes = line.iter().take_while(|ch| **ch == b'>').count();
                if line[quotes..].starts_with(b"From ") {
                    chunk = &line[1..];
                }
            }
        }
        if started && !separator && !too_large {
            if message.len() + chunk.len() > MAIL_LIMIT {
                too_large = true;
                message.clear();
            } else {
                message.extend_from_slice(chunk);
            }
        }
        at_start = line.ends_with(b"\n");
    }
    accept(&message)
}

pub fn import_with_progress(
    db: &Store,
    paths: &[PathBuf],
    mut progress: impl FnMut(ImportStats),
) -> Result<ImportStats> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let mut group = Vec::new();
    let mut index = None;
    let mut bytes = 0usize;
    let mut stats = ImportStats::default();
    let mut accept = |raw: &[u8]| -> Result<()> {
        let Ok(message) = parse(raw) else {
            stats.skipped += 1;
            return Ok(());
        };
        bytes = bytes.saturating_add(raw.len());
        group.push(message);
        if group.len() >= 256 || bytes >= 8 << 20 {
            let total = group.len();
            let added = flush_import(db, &mut group, &mut index)?;
            stats.added += added;
            stats.duplicates += total - added;
            bytes = 0;
            progress(stats);
        }
        Ok(())
    };
    for path in paths {
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path);
        let Ok((file, meta)) = file.and_then(|f| f.metadata().map(|meta| (f, meta))) else {
            accept(&[])?;
            continue;
        };
        if !meta.is_file() {
            accept(&[])?;
        } else if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mbox"))
        {
            read_archive(file, &mut accept)?;
        } else {
            let mut bytes = Vec::new();
            if meta.len() <= MAIL_LIMIT as u64
                && file
                    .take(MAIL_LIMIT as u64 + 1)
                    .read_to_end(&mut bytes)
                    .is_ok()
            {
                accept(&bytes)?;
            } else {
                accept(&[])?;
            }
        }
    }
    let total = group.len();
    let added = flush_import(db, &mut group, &mut index)?;
    stats.added += added;
    stats.duplicates += total - added;
    Ok(stats)
}
pub fn import(db: &Store, paths: &[PathBuf]) -> Result<usize> {
    let stats = import_with_progress(db, paths, |_| {})?;
    ensure!(
        stats.skipped == 0,
        "已导入 {} 封，跳过 {} 项无效或过大的邮件",
        stats.added,
        stats.skipped
    );
    Ok(stats.added)
}
pub fn split_quote(s: &str) -> (&str, &str) {
    let mut index = 0;
    for line in s.split_inclusive('\n') {
        let t = line.trim();
        if t.starts_with('>')
            || t.starts_with("-----Original Message-----")
            || t.starts_with("---------- Forwarded message")
            || (t.starts_with("On ") && t.ends_with("wrote:"))
            || t.ends_with("写道：")
            || t.ends_with("写道:")
        {
            break;
        }
        index += line.len();
    }
    (&s[..index], &s[index..])
}
pub fn validate_address(a: &str) -> bool {
    let Some((local, host)) = a.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !host.is_empty()
        && !host.contains('@')
        && a.len() < 255
        && !a
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || "<>(),;:\\\"".contains(ch))
}
pub fn addresses(s: &str) -> Result<Vec<String>> {
    ensure!(!s.contains(['\r', '\n', '\0']), "收件人包含非法换行");
    let mut start = 0;
    let (mut quote, mut escaped) = (false, false);
    let mut addresses = Vec::new();
    for (i, ch) in s.char_indices().chain(std::iter::once((s.len(), ','))) {
        if escaped {
            escaped = false;
            continue;
        }
        if quote && ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' {
            quote = !quote;
            continue;
        }
        if quote || !matches!(ch, ',' | '，' | ';' | '；') {
            continue;
        }
        let part = s[start..i].trim();
        start = i + ch.len_utf8();
        if part.is_empty() {
            continue;
        }
        if part.contains(['<', '>']) {
            ensure!(
                part.matches('<').count() == 1
                    && part.matches('>').count() == 1
                    && part.ends_with('>'),
                "请检查收件人括号"
            );
        }
        let value = email(part);
        ensure!(validate_address(value), "请检查收件人地址");
        addresses.push(value.to_string());
    }
    ensure!(!quote && !escaped, "请检查收件人引号");
    Ok(addresses)
}

pub fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "ics" => "text/calendar",
        "zip" => "application/zip",
        "eml" => "message/rfc822",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}
pub fn build(draft: &Draft, from: &str, mid: &str) -> Result<Vec<u8>> {
    encode(draft, from, mid, true)
}
pub fn draft_rfc822(draft: &Draft, from: &str, mid: &str) -> Result<Vec<u8>> {
    encode(draft, from, mid, false)
}
fn encode(draft: &Draft, from: &str, mid: &str, require_recipient: bool) -> Result<Vec<u8>> {
    ensure!(
        validate_address(from) && validate_address(mid),
        "发件地址或邮件标识无效"
    );
    ensure!(
        !draft.subject.contains(['\r', '\n', '\0']),
        "主题中不可包含换行"
    );
    let (to, cc, bcc) = (
        addresses(&draft.to)?,
        addresses(&draft.cc)?,
        addresses(&draft.bcc)?,
    );
    ensure!(
        !require_recipient || !to.is_empty() || !cc.is_empty() || !bcc.is_empty(),
        "请填写收件人"
    );
    let mut builder = MessageBuilder::new()
        .from(from)
        .subject(draft.subject.as_str())
        .message_id(mid)
        .text_body(draft.body.as_str());
    if !to.is_empty() {
        builder = builder.to(to);
    }
    if !cc.is_empty() {
        builder = builder.cc(cc);
    }
    if !bcc.is_empty() {
        builder = builder.bcc(bcc);
    }
    if draft.rich {
        builder = builder.html_body(draft.styles.html(&draft.body));
    }
    if !draft.in_reply_to.is_empty() {
        ensure!(
            !draft.in_reply_to.contains(['\r', '\n', '<', '>'])
                && !draft
                    .references
                    .iter()
                    .any(|s| s.contains(['\r', '\n', '<', '>'])),
            "回复的引用无效"
        );
        builder = builder
            .in_reply_to(draft.in_reply_to.as_str())
            .references(draft.references.as_slice());
    }
    let mut size = 0u64;
    for file in &draft.files {
        use std::{io::Read, os::unix::fs::OpenOptionsExt};
        let source = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(file)
            .context("附件已移动或无法读取")?;
        let meta = source.metadata()?;
        ensure!(meta.is_file(), "只能添加文件作为附件");
        size = size.saturating_add(meta.len());
        if size > crate::draft_files::LIMIT {
            bail!("附件超过 25 MB，请减小文件后重试");
        }
        let name = safe_name(&file.file_name().context("文件名无效")?.to_string_lossy());
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        source.take(meta.len() + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 == meta.len(), "附件正在修改，请稍后重试");
        crate::draft_files::check(&draft.id, file, &bytes)?;
        builder = builder.attachment(content_type(file), name, bytes);
    }
    Ok(builder.write_to_vec()?)
}
pub fn response(m: &Message, settings: &Settings, reply_all: bool, forward: bool) -> Draft {
    let own = |a: &str| {
        settings.account.eq_ignore_ascii_case(a)
            || settings.aliases.iter().any(|v| v.eq_ignore_ascii_case(a))
    };
    let to = m.headers.get("reply-to").unwrap_or(&m.from);
    let prefix = if forward { "Fwd:" } else { "Re:" };
    let mut draft = Draft::blank();
    draft.subject = if m.subject.to_lowercase().starts_with(&prefix.to_lowercase()) {
        m.subject.clone()
    } else {
        format!("{prefix} {}", m.subject)
    };
    if !forward {
        if settings.oauth_client_id.is_empty() || !m.uid.starts_with("local:") {
            draft.thread = m.thread.clone();
        }
        draft.in_reply_to = m.rfc_id.clone();
        draft.references = m.references.clone();
        if !m.rfc_id.is_empty() {
            draft.references.push(m.rfc_id.clone());
        }
        draft.to = if own(email(to)) {
            m.to.clone()
        } else {
            to.clone()
        };
        if reply_all {
            let mut seen = draft
                .to
                .split(',')
                .map(|s| email(s).to_lowercase())
                .collect::<std::collections::HashSet<_>>();
            draft.cc =
                m.to.split(',')
                    .chain(m.cc.split(','))
                    .map(email)
                    .filter(|s| !s.is_empty() && !own(s) && seen.insert(s.to_lowercase()))
                    .collect::<Vec<_>>()
                    .join(", ");
        }
    }
    let quote = m
        .text
        .lines()
        .map(|l| format!("> {l}"))
        .collect::<Vec<_>>()
        .join("\n");
    draft.body = format!("\n{}\n\n{} 写道：\n{quote}", settings.signature, m.from);
    draft
}

pub fn mailto(url: &url::Url) -> Result<Draft> {
    ensure!(
        url.scheme() == "mailto" && url.host_str().is_none() && url.as_str().len() <= 64 * 1024,
        "邮件链接无效"
    );
    let encoded = format!("to={}", url.path().replace('+', "%2B").replace('&', "%26"));
    let mut draft = Draft::blank();
    let args = url.query().unwrap_or_default().replace('+', "%2B");
    for (key, value) in url::form_urlencoded::parse(encoded.as_bytes())
        .chain(url::form_urlencoded::parse(args.as_bytes()))
    {
        match key.to_ascii_lowercase().as_str() {
            "to" | "cc" | "bcc" => {
                let field = if key.eq_ignore_ascii_case("to") {
                    &mut draft.to
                } else if key.eq_ignore_ascii_case("cc") {
                    &mut draft.cc
                } else {
                    &mut draft.bcc
                };
                for a in addresses(&value)? {
                    if !field.is_empty() {
                        field.push_str(", ");
                    }
                    field.push_str(&a);
                }
            }
            "subject" => {
                ensure!(!value.chars().any(char::is_control), "链接中的主题无效");
                draft.subject = value.into_owned();
            }
            "body" => draft.body = value.replace("\r\n", "\n").replace('\r', "\n"),
            // Never accept a filename, in-reply-to, sending command or raw header.
            _ => {}
        }
    }
    Ok(draft)
}

#[derive(Default)]
pub struct Unsubscribe {
    pub address: String,
    pub subject: String,
    pub body: String,
    pub https: String,
}
impl Unsubscribe {
    pub fn parse(header: &str) -> Result<Self> {
        let mut options = Self::default();
        for link in header.split(',') {
            let trimmed = link.trim().trim_matches(['<', '>']);
            if trimmed.len() > 8192 || trimmed.chars().any(char::is_control) {
                continue;
            }
            let Ok(url) = url::Url::parse(trimmed) else {
                continue;
            };
            if !url.username().is_empty() || url.password().is_some() {
                continue;
            }
            if url.scheme() == "mailto" && options.address.is_empty() && url.host_str().is_none() {
                let encoded = format!(
                    "recipient={}",
                    url.path().replace('+', "%2B").replace('&', "%26")
                );
                let Some((_, address)) = url::form_urlencoded::parse(encoded.as_bytes()).next()
                else {
                    continue;
                };
                if !validate_address(&address) {
                    continue;
                }
                options.address = address.into_owned();
                options.subject = "unsubscribe".into();
                for (k, v) in url.query_pairs() {
                    match k.as_ref() {
                        "subject" if !v.chars().any(char::is_control) => {
                            options.subject = v.into_owned()
                        }
                        "body" => options.body = v.into_owned(),
                        _ => {}
                    }
                }
            } else if url.scheme() == "https" && options.https.is_empty() && url.has_host() {
                options.https = url.to_string();
            }
        }
        ensure!(
            !options.address.is_empty() || !options.https.is_empty(),
            "未找到安全的退订方式"
        );
        Ok(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() -> Result<()> {
        let dir = std::env::temp_dir().join(unique());
        std::fs::create_dir(&dir)?;
        let file = dir.join("电子发票.txt");
        std::fs::write(&file, "金额 200")?;
        let mut d = Draft {
            to: "小海 <hai@example.test>".into(),
            cc: "fan@example.test".into(),
            bcc: "hidden@example.test".into(),
            subject: "你好 🌊".into(),
            body: "请看 发票\n<script>alert(1)</script>".into(),
            files: vec![file],
            ..Draft::blank()
        };
        d.styles.toggle(
            "请看 ".len().."请看 发票".len(),
            crate::rich::BOLD,
            d.body.len(),
        );
        let raw = build(&d, "me@example.test", "abc@local.test")?;
        let m = parse(&raw)?;
        assert_eq!(m.subject, d.subject);
        assert!(m.to.contains("hai@example.test"));
        assert_eq!(m.rfc_id, "abc@local.test");
        assert!(!m.html.contains("<script>"));
        assert!(m.html.contains("<strong>发票</strong>"));
        assert_eq!(
            crate::rich::Styles::from_alternative(&m.text, &m.html),
            d.styles
        );
        assert_eq!(m.parts[0].data, "金额 200".as_bytes());
        let r = response(&m, &Settings::with_account("hai@example.test"), true, false);
        assert!(r.cc.contains("fan@example.test"));
        assert!(!r.cc.contains("hidden"));
        let reply = parse(&build(&r, "hai@example.test", "reply@local.test")?)?;
        assert_eq!(reply.thread, m.thread);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn mailto_never_adds_files_or_headers() -> Result<()> {
        let d = mailto(&url::Url::parse(
            "mailto:test+1@example.test?cc=a%40example.test&subject=R%26D&body=OK%0D%0A2&attach=file:///tmp/private&from=other",
        )?)?;
        assert_eq!(d.to, "test+1@example.test");
        assert_eq!(d.cc, "a@example.test");
        assert_eq!(d.subject, "R&D");
        assert_eq!(d.body, "OK\n2");
        assert!(d.files.is_empty());
        assert!(
            mailto(&url::Url::parse(
                "mailto:foo@test?subject=hello%0ABcc:b@example.test"
            )?)
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn unsubscribe_never_adds_hidden_recipients() {
        let parsed=Unsubscribe::parse("<mailto:list+abc%40example.test?cc=bad@example.test&bcc=other@example.test&subject=hi%0ABcc:bad&body=bye>,<https://news.test/opt?a=CaseSensitive>").unwrap();
        assert_eq!(parsed.address, "list+abc@example.test");
        assert_eq!(parsed.body, "bye");
        assert_eq!(parsed.subject, "unsubscribe");
        assert_eq!(parsed.https, "https://news.test/opt?a=CaseSensitive");
        for header in [
            "<mailto:invalid>",
            "<mailto:user%40a.test%2Cbad%40b.test>",
            "<https://user:pass@news.test/>",
            "<javascript:alert()>",
        ] {
            assert!(Unsubscribe::parse(header).is_err(), "{header}");
        }
    }
    #[test]
    fn injection_and_paths() {
        assert!(addresses("a@example.test\r\nBcc: o@example.test").is_err());
        assert_eq!(safe_name("../../.bad.txt"), "bad.txt");
        let long = safe_name(&format!("{}.pdf", "🌐".repeat(110)));
        assert!(long.len() <= 228 && long.ends_with(".pdf"));
        assert_eq!(
            addresses("\"Tao, Jane\" <jane@example.test>， 李明 <li@foo.test>").unwrap(),
            ["jane@example.test", "li@foo.test"]
        );
        assert!(addresses("a <a@test> b <b@test>").is_err());
        assert_eq!(split_quote("正文\n> 引用"), ("正文\n", "> 引用"));
        let draft = Draft {
            to: "x@y.test".into(),
            subject: "ok\nX-Fake: yes".into(),
            ..Draft::blank()
        };
        assert!(build(&draft, "me@test.test", "id@test.test").is_err());
    }
}
