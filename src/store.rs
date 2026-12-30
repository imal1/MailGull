use crate::model::*;
use crate::search::tokens;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

mod category;

// User edits take priority over optional post-import index maintenance.
static USER_ACTIVITY: AtomicU64 = AtomicU64::new(0);
pub fn foreground_activity() {
    USER_ACTIVITY.fetch_add(1, Ordering::Relaxed);
}

pub struct Store {
    pub conn: Connection,
}
const INDEX_SCHEMA:&str="CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5(sender,recipients,cc,bcc,subject,body,files,tokenize='unicode61 remove_diacritics 2');
  CREATE VIRTUAL TABLE IF NOT EXISTS subject_search USING fts5(subject,tokenize='unicode61 remove_diacritics 2')";
pub fn base() -> PathBuf {
    #[cfg(any(debug_assertions, test, feature = "ui-tests"))]
    if let Some(path) = std::env::var_os("MAILGULL_HOME") {
        return path.into();
    }
    PathBuf::from(std::env::var_os("HOME").expect("HOME"))
        .join("Library/Application Support/MailGull")
}
pub fn private_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    Ok(())
}
fn enough_space(file: &str, required: u64) -> bool {
    let Ok(name) = std::ffi::CString::new(file) else {
        return false;
    };
    let mut fs = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // statvfs writes a complete structure on success.
    if unsafe { libc::statvfs(name.as_ptr(), fs.as_mut_ptr()) } != 0 {
        return false;
    }
    let fs = unsafe { fs.assume_init() };
    u64::from(fs.f_bavail).saturating_mul(fs.f_frsize) >= required
}
pub fn account_path(account: &str) -> PathBuf {
    use sha2::{Digest, Sha256};
    let id = format!("{:x}", Sha256::digest(account.to_lowercase().as_bytes()));
    base().join("accounts").join(id).join("mail.sqlite")
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            private_dir(parent)?;
        }
        Self::init(Connection::open(path)?)
    }
    pub fn memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }
    fn init(conn: Connection) -> Result<Self> {
        crate::native::register_fts(&conn)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA foreign_keys=ON;PRAGMA journal_mode=WAL;PRAGMA synchronous=NORMAL;PRAGMA temp_store=MEMORY;PRAGMA cache_size=-32768;PRAGMA mmap_size=536870912;")?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        ensure!(version <= 7, "数据库来自更新的 MailGull 版本");
        if version < 7 {
            let tx = rusqlite::Transaction::new_unchecked(
                &conn,
                rusqlite::TransactionBehavior::Immediate,
            )?;
            tx.execute_batch(include_str!("schema.sql"))?;
            if version < 4 {
                // Unique mail IDs make sum equivalent to OR, even for signed bit 63.
                tx.execute("INSERT OR REPLACE INTO address_masks SELECT role,address,mail>>6,sum(1<<(mail&63)) FROM addresses GROUP BY role,address,mail>>6",[])?;
            }
            if version == 0 {
                tx.execute_batch(INDEX_SCHEMA)?;
                tx.execute("INSERT OR IGNORE INTO kv VALUES('index_version','4')", [])?;
            }
            tx.commit()?;
        }
        let db = Self { conn };
        if db.get("index_version")?.as_deref() != Some("4")
            || db.conn.query_row(
                "SELECT count(*) FROM sqlite_master WHERE name IN ('search','subject_search')",
                [],
                |r| r.get::<_, i64>(0),
            )? != 2
        {
            db.rebuild_index()?;
        }
        db.backfill_inbox_categories()?;
        Ok(db)
    }
    pub fn get(&self, k: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM kv WHERE key=?", [k], |r| r.get(0))
            .optional()?)
    }
    pub fn set(&self, k: &str, v: &str) -> Result<()> {
        self.conn
            .execute("INSERT OR REPLACE INTO kv VALUES(?,?)", [k, v])?;
        Ok(())
    }
    pub fn settings(&self) -> Result<Settings> {
        match self.get("settings")? {
            Some(v) => Ok(serde_json::from_str(&v)?),
            None => Ok(Settings::with_account("local")),
        }
    }
    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        self.set("settings", &serde_json::to_string(s)?)
    }
    pub fn edit_settings(&self, edit: impl FnOnce(&mut Settings)) -> Result<Settings> {
        self.transaction(|db| {
            let mut s = db.settings()?;
            edit(&mut s);
            db.save_settings(&s)?;
            Ok(s)
        })
    }
    pub fn save_local_preferences(&self, local: &Settings) -> Result<Settings> {
        self.edit_settings(|current| {
            current.signature.clone_from(&local.signature);
            current.undo = local.undo;
            if current.account == "local" {
                current.aliases.clone_from(&local.aliases);
            }
            current.dark = local.dark;
            current.auto_dark = local.auto_dark;
            current.compact = local.compact;
            current.split = local.split;
            current.notifications = local.notifications;
            current.model_url.clone_from(&local.model_url);
            current.model.clone_from(&local.model);
            current.model_local_confirmed = local.model_local_confirmed;
            current.model_key_saved = local.model_key_saved;
            current.disable_stream = local.disable_stream;
            current.disable_auto_update = local.disable_auto_update;
            current.translation.clone_from(&local.translation);
            current.block_remote_images = local.block_remote_images;
            current.trusted_senders.clone_from(&local.trusted_senders);
        })
    }
    pub fn transaction<T>(&self, f: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        if !self.conn.is_autocommit() {
            return f(self);
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let value = f(self)?;
        tx.commit()?;
        Ok(value)
    }
    pub(crate) fn read_transaction<T>(&self, f: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        if !self.conn.is_autocommit() {
            return f(self);
        }
        let tx = self.conn.unchecked_transaction()?;
        let value = f(self)?;
        tx.commit()?;
        Ok(value)
    }
    pub fn rebuild_index(&self) -> Result<()> {
        self.transaction(|db|{
            db.conn.execute_batch("DROP TABLE IF EXISTS search; DROP TABLE IF EXISTS subject_search; DELETE FROM addresses; DELETE FROM address_masks; DELETE FROM frequent_terms; DELETE FROM kv WHERE key='frequent_through'")?;
            db.conn.execute_batch(INDEX_SCHEMA)?;
            let mut st=db.conn.prepare("SELECT id,data FROM content")?;
            let mut rows=st.query([])?;
            while let Some(r)=rows.next()? {
                let m:Message=serde_json::from_str(&r.get::<_,String>(1)?)?;
                db.index(r.get(0)?,&m)?;
            }
            db.conn.execute("INSERT INTO search(search) VALUES('optimize')",[])?;
            db.conn.execute("INSERT INTO subject_search(subject_search) VALUES('optimize')",[])?;
            db.set("index_version","4")?;
            db.set("rebuilt",&unique())
        })
    }
    // Merge postings after bulk insertion, then lay out a small or medium
    // mailbox contiguously if the volume can hold SQLite's temporary copy.
    // Every step is transactional. Interrupted maintenance never invalidates
    // the already committed mail or the search index.
    pub fn optimize_search(&mut self) -> Result<bool> {
        ensure!(self.conn.is_autocommit(), "请在当前写入完成后优化索引");
        let start = USER_ACTIVITY.load(Ordering::Relaxed);
        self.conn.progress_handler(
            5000,
            Some(move || USER_ACTIVITY.load(Ordering::Relaxed) != start),
        )?;
        let result = (|| -> rusqlite::Result<bool> {
            self.conn
                .execute("INSERT INTO search(search) VALUES('optimize')", [])?;
            self.conn.execute(
                "INSERT INTO subject_search(subject_search) VALUES('optimize')",
                [],
            )?;
            crate::search::frequent::prepare(self)?;
            let Some(file) = self.conn.path().filter(|s| !s.is_empty()) else {
                return Ok(false);
            };
            let pages: i64 = self.conn.query_row("PRAGMA page_count", [], |r| r.get(0))?;
            let page: i64 = self.conn.query_row("PRAGMA page_size", [], |r| r.get(0))?;
            let bytes = pages.saturating_mul(page) as u64;
            if bytes > 1 << 30 || !enough_space(file, bytes.saturating_mul(3)) {
                return Ok(false);
            }
            self.conn
                .execute_batch("VACUUM; PRAGMA wal_checkpoint(PASSIVE)")?;
            Ok(true)
        })();
        self.conn.progress_handler(0, None::<fn() -> bool>)?;
        match result {
            Ok(compacted) => Ok(compacted),
            Err(err)
                if matches!(
                    err.sqlite_error_code(),
                    Some(
                        rusqlite::ErrorCode::OperationInterrupted
                            | rusqlite::ErrorCode::DatabaseBusy
                            | rusqlite::ErrorCode::DatabaseLocked
                    )
                ) =>
            {
                Ok(false)
            }
            Err(err) => Err(err.into()),
        }
    }
    pub fn integrity(&self) -> Result<()> {
        self.conn
            .execute("INSERT INTO search(search) VALUES('integrity-check')", [])?;
        self.conn.execute(
            "INSERT INTO subject_search(subject_search) VALUES('integrity-check')",
            [],
        )?;
        let missing:bool=self.conn.query_row("SELECT (SELECT count(*) FROM search) != (SELECT count(*) FROM mail) OR (SELECT count(*) FROM subject_search) != (SELECT count(*) FROM mail)",[],|r|r.get(0))?;
        ensure!(!missing, "索引与邮件数量不一致");
        let consistent: bool = self.conn.query_row("WITH expected AS (SELECT role,address,mail>>6 AS block,sum(1<<(mail&63)) AS word FROM addresses GROUP BY role,address,mail>>6) SELECT NOT EXISTS(SELECT * FROM expected EXCEPT SELECT * FROM address_masks) AND NOT EXISTS(SELECT * FROM address_masks EXCEPT SELECT * FROM expected)", [], |r|r.get(0))?;
        ensure!(consistent, "邮箱地址索引不一致");
        crate::search::frequent::verify(self)
    }
    fn index(&self, id: i64, m: &Message) -> Result<()> {
        let mut address = self
            .conn
            .prepare_cached("INSERT OR IGNORE INTO addresses VALUES(?,?,?)")?;
        for (field, values) in [
            ("from", &m.from),
            ("to", &m.to),
            ("cc", &m.cc),
            ("bcc", &m.bcc),
        ] {
            for recipient in values.split(',') {
                let mailbox = email(recipient.trim());
                if !mailbox.is_empty() {
                    address.execute(params![field, mailbox.to_lowercase(), id])?;
                }
            }
        }
        for (name, role) in [
            ("delivered-to", "deliveredto"),
            ("list-id", "list"),
            ("list-post", "list"),
        ] {
            if let Some(value) = m.headers.get(name) {
                for part in value.split(',') {
                    let joined = email(part.trim()).to_lowercase();
                    let text = joined
                        .strip_prefix("mailto:")
                        .unwrap_or(&joined)
                        .split('?')
                        .next()
                        .unwrap_or_default();
                    if !text.is_empty() {
                        address.execute(params![role, text, id])?;
                    }
                }
            }
        }
        let files = m
            .parts
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let subject = tokens(&m.subject);
        self.conn
            .prepare_cached("INSERT INTO subject_search(rowid,subject) VALUES(?,?)")?
            .execute(params![id, subject])?;
        self.conn.prepare_cached("INSERT INTO search(rowid,sender,recipients,cc,bcc,subject,body,files) VALUES(?,?,?,?,?,?,?,?)")?
            .execute(params![id,tokens(&m.from),tokens(&m.to),tokens(&m.cc),tokens(&m.bcc),subject,tokens(&format!("{}\n{}",m.text,m.attachment_text)),tokens(&files)])?;
        Ok(())
    }
    fn tags(&self, id: i64, labels: &[String]) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM tags WHERE mail=?")?
            .execute([id])?;
        let mut add = self
            .conn
            .prepare_cached("INSERT OR IGNORE INTO tags(mail,tag) VALUES(?,?)")?;
        for name in labels {
            add.execute(params![id, name.to_lowercase()])?;
        }
        Ok(())
    }
    pub fn upsert(&self, m: &Message) -> Result<i64> {
        self.transaction(|db| db.write(m))
    }
    fn write(&self, m: &Message) -> Result<i64> {
        ensure!(!m.uid.is_empty() && !m.thread.is_empty(), "邮件缺少标识");
        self.conn
            .prepare_cached("INSERT OR IGNORE INTO threads(uid) VALUES(?)")?
            .execute([&m.thread])?;
        let tid: i64 = self
            .conn
            .prepare_cached("SELECT tid FROM threads WHERE uid=?")?
            .query_row([&m.thread], |r| r.get(0))?;
        let mut labels = m.labels.clone();
        let (mut star, mut snooze) = (m.star, m.snooze);
        let previous: Option<(i64, String, u8, i64)> = self
            .conn
            .prepare_cached("SELECT id,labels,star,snooze FROM mail WHERE uid=?")?
            .query_row([&m.uid], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()?;
        let fixed_id = previous.as_ref().map(|v| v.0);
        if let Some((id, old, color, due)) = previous {
            // Replacements can change text without allocating a new mail ID.
            // Keep only the prefix still covered by the persisted posting maps.
            self.conn.prepare_cached("UPDATE kv SET value=CAST(?1-1 AS TEXT) WHERE key='frequent_through' AND CAST(value AS INTEGER)>=?1")?
                .execute([id])?;
            let old: Vec<String> = serde_json::from_str(&old)?;
            for key in old {
                if (matches!(key.as_str(), "MUTED" | "SNOOZED") || key.starts_with("local:"))
                    && !labels.contains(&key)
                {
                    labels.push(key);
                }
            }
            if due > 0 {
                snooze = due;
            }
            self.overlay_pending(&m.uid, &mut labels)?;
            if color > 0 && labels.iter().any(|s| s == "STARRED") {
                star = color;
            }
            self.conn
                .prepare_cached("DELETE FROM subject_search WHERE rowid=?")?
                .execute([id])?;
            self.conn
                .prepare_cached("DELETE FROM search WHERE rowid=?")?
                .execute([id])?;
            for sql in [
                "DELETE FROM headers WHERE mail=?",
                "DELETE FROM attachment WHERE mail=?",
                "DELETE FROM cards WHERE mail=?",
                "DELETE FROM addresses WHERE mail=?",
            ] {
                self.conn.prepare_cached(sql)?.execute([id])?;
            }
        }
        if !labels.iter().any(|tag| tag == "MUTED")
            && self
                .conn
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM mail WHERE tid=? AND (flags & ?)!=0)")?
                .query_row(params![tid, bits::MUTED], |r| r.get::<_, bool>(0))?
        {
            labels.push("MUTED".into());
        }
        if labels
            .iter()
            .any(|tag| matches!(tag.as_str(), "SPAM" | "TRASH"))
        {
            labels.retain(|tag| tag != "SNOOZED");
            snooze = 0;
        }
        if snooze > 0 || labels.iter().any(|tag| tag == "MUTED") {
            labels.retain(|tag| tag != "INBOX");
        }
        if category::eligible(&m.uid, &labels)
            && let Some(tag) = category::infer(&m.from, &m.subject, &m.headers)
        {
            labels.push(tag.into());
        }
        let flags =
            m.metadata_flags() | bits::labels(&labels) | if snooze > 0 { bits::SNOOZED } else { 0 };
        let files = m
            .parts
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        let id:i64=self.conn.prepare_cached(
            "INSERT INTO mail(id,uid,tid,ts,bytes,flags,sender,subject,snippet,labels,star,snooze,files,rfc_id)
              VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(uid) DO UPDATE SET
              tid=excluded.tid,ts=excluded.ts,bytes=excluded.bytes,flags=excluded.flags,sender=excluded.sender,
              subject=excluded.subject,snippet=excluded.snippet,labels=excluded.labels,star=excluded.star,
              snooze=excluded.snooze,files=excluded.files,rfc_id=excluded.rfc_id RETURNING id")?
            .query_row(params![fixed_id,m.uid,tid,m.ts,m.size,flags,m.from,m.subject,compact(&crate::markup::clean_plain(&m.text,&m.html),148),serde_json::to_string(&labels)?,star,snooze,files,m.rfc_id],|r|r.get(0))?;
        self.conn
            .prepare_cached("INSERT OR REPLACE INTO content VALUES(?,?)")?
            .execute(params![id, serde_json::to_string(m)?])?;
        self.index(id, m)?;
        self.tags(id, &labels)?;
        for (name, value) in &m.headers {
            self.conn
                .prepare_cached("INSERT OR REPLACE INTO headers VALUES(?,?,?)")?
                .execute(params![id, name.to_lowercase(), value.to_lowercase()])?;
        }
        for (slot, part) in m.parts.iter().enumerate() {
            self.conn
                .prepare_cached("INSERT INTO attachment VALUES(?,?,?)")?
                .execute(params![id, slot, part.data])?;
        }
        for c in &m.cards {
            self.conn
                .prepare_cached("INSERT OR REPLACE INTO cards VALUES(?,?,?,?)")?
                .execute(params![id, c.key, serde_json::to_string(c)?, c.due])?;
        }
        if m.uid.starts_with("local:draft:") {
            return Ok(id);
        }
        for addr in [&m.from, &m.to, &m.cc]
            .into_iter()
            .flat_map(|s| s.split(','))
        {
            let a = email(addr);
            if a.contains('@') {
                self.conn.prepare_cached("INSERT INTO contacts(address,name,last_seen) VALUES(?,?,?) ON CONFLICT(address)
                     DO UPDATE SET name=CASE WHEN excluded.name!=excluded.address THEN excluded.name ELSE name END,last_seen=MAX(excluded.last_seen,last_seen)")?
                    .execute(params![a.to_lowercase(),display_name(addr),m.ts])?;
            }
        }
        Ok(id)
    }
    pub fn remove(&self, uid: &str) -> Result<()> {
        self.transaction(|db| {
            db.conn.execute(
                "DELETE FROM search WHERE rowid=(SELECT id FROM mail WHERE uid=?)",
                [uid],
            )?;
            db.conn.execute(
                "DELETE FROM subject_search WHERE rowid=(SELECT id FROM mail WHERE uid=?)",
                [uid],
            )?;
            db.conn.execute("DELETE FROM mail WHERE uid=?", [uid])?;
            db.conn
                .execute("DELETE FROM work WHERE kind='labels' AND uid=?", [uid])?;
            Ok(())
        })
    }
    pub fn message(&self, id: i64) -> Result<Message> {
        let (data, labels, star, due): (String, String, u8, i64) = self.conn.query_row(
            "SELECT data,labels,star,snooze FROM mail JOIN content USING(id) WHERE id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        let mut m: Message = serde_json::from_str(&data)?;
        m.id = id;
        m.labels = serde_json::from_str(&labels)?;
        m.star = star;
        m.snooze = due;
        Ok(m)
    }
    pub fn thread(&self, tid: i64) -> Result<Vec<Message>> {
        self.ids("SELECT id FROM mail WHERE tid=? ORDER BY ts,id", [tid])?
            .into_iter()
            .map(|id| self.message(id))
            .collect()
    }
    pub fn ids(&self, sql: &str, args: impl rusqlite::Params) -> Result<Vec<i64>> {
        Ok(self
            .conn
            .prepare_cached(sql)?
            .query_map(args, |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn attachment(&self, id: i64, slot: usize) -> Result<Vec<u8>> {
        Ok(self.conn.query_row(
            "SELECT bytes FROM attachment WHERE mail=? AND slot=?",
            params![id, slot],
            |r| r.get(0),
        )?)
    }
    pub fn opened(&self, tid: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE threads SET opens=MIN(opens+1,255) WHERE tid=?",
            [tid],
        )?;
        self.conn.execute(
            "INSERT INTO changed(mail) SELECT id FROM mail WHERE tid=?",
            [tid],
        )?;
        Ok(())
    }
    pub fn summary(&self, id: i64, count: usize) -> Result<Summary> {
        let mut st = self.conn.prepare_cached(
            "SELECT tid,ts,flags,sender,subject,snippet,labels,star,files FROM mail WHERE id=?",
        )?;
        let mut rows = st.query([id])?;
        let r = rows.next()?.context("邮件已移除")?;
        Ok(Summary {
            id,
            star_id: id,
            tid: r.get(0)?,
            ts: r.get(1)?,
            flags: r.get(2)?,
            sender: r.get(3)?,
            subject: r.get(4)?,
            snippet: r.get(5)?,
            labels: serde_json::from_str(&r.get::<_, String>(6)?)?,
            star: r.get(7)?,
            files: r.get(8)?,
            count,
        })
    }
    pub(crate) fn complete_summary(&self, item: &mut Summary, hidden: bool) -> Result<()> {
        use bits::*;
        let mut stmt=self.conn.prepare_cached(
            "SELECT id,flags,star,labels,files FROM mail WHERE tid=? AND (flags & ?)=0 ORDER BY ts DESC,id DESC")?;
        let mut other = stmt.query(params![item.tid, if hidden { 0 } else { HIDDEN }])?;
        item.count = 0;
        while let Some(row) = other.next()? {
            item.count += 1;
            let flags: u64 = row.get(1)?;
            if flags & STAR != 0 && !item.has(STAR) {
                item.star_id = row.get(0)?;
                item.star = row.get(2)?;
            }
            item.flags |= flags & (UNREAD | IMPORTANT | STAR | FILE | USER);
            if item.files.is_empty() && flags & FILE != 0 {
                item.files = row.get(4)?;
            }
            if flags & USER != 0 {
                for tag in serde_json::from_str::<Vec<String>>(&row.get::<_, String>(3)?)? {
                    if bits::label(&tag.to_lowercase()) == USER && !item.labels.contains(&tag) {
                        item.labels.push(tag);
                    }
                }
            }
        }
        Ok(())
    }
    pub fn modify(&self, ids: &[i64], delta: &Delta, remote: bool) -> Result<()> {
        self.transaction(|db| {
            for &id in ids {
                let (uid, source, flags, star, snooze): (String, String, u64, u8, i64) = db
                    .conn
                    .prepare_cached("SELECT uid,labels,flags,star,snooze FROM mail WHERE id=?")?
                    .query_row([id], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                    })?;
                if delta.snooze.is_some_and(|v| v > 0) {
                    ensure!(
                        flags & (bits::HIDDEN | bits::DRAFT) == 0,
                        "请先将邮件移出垃圾邮件、回收站或草稿"
                    );
                }
                let mut updated: Vec<String> = serde_json::from_str(&source)?;
                let remote_change = if remote
                    && !uid.starts_with("local:")
                    && !uid.starts_with("pop:")
                    && flags & bits::DRAFT == 0
                {
                    let mut change = delta.clone();
                    change.add.retain(|tag| !updated.contains(tag));
                    change.remove.retain(|tag| updated.contains(tag));
                    if uid.starts_with("imap:") || uid.starts_with("smtp:") {
                        let synced = |s: &String| {
                            matches!(
                                s.as_str(),
                                "UNREAD" | "STARRED" | "TRASH" | "SPAM" | "INBOX"
                            ) && delta.snooze.is_none_or(|ts| ts == 0)
                                && !delta.add.iter().any(|a| a == "MUTED")
                        };
                        change.add.retain(synced);
                        change.remove.retain(synced);
                    }
                    change
                } else {
                    Delta::default()
                };
                delta.apply(&mut updated);
                // An IMAP move can reuse a message first seen outside the inbox.
                if flags & bits::INBOX == 0
                    && category::eligible(&uid, &updated)
                    && let Some(tag) = db.cached_category(id)?
                {
                    updated.push(tag.into());
                }
                let new_star = if updated.iter().any(|s| s == "STARRED") {
                    delta.star.unwrap_or(star)
                } else {
                    0
                };
                let due = delta.snooze.unwrap_or(snooze);
                let metadata = if delta.remove.iter().any(|tag| {
                    matches!(
                        tag.as_str(),
                        "CATEGORY_PURCHASES" | "CATEGORY_RESERVATIONS" | "ENCRYPTEDMAIL"
                    )
                }) {
                    db.message(id)?.metadata_flags()
                } else {
                    flags & bits::METADATA
                };
                let new_flags =
                    metadata | bits::labels(&updated) | if due > 0 { bits::SNOOZED } else { 0 };
                db.conn
                    .prepare_cached("UPDATE mail SET labels=?,flags=?,star=?,snooze=? WHERE id=?")?
                    .execute(params![
                        serde_json::to_string(&updated)?,
                        new_flags,
                        new_star,
                        due,
                        id
                    ])?;
                db.tags(id, &updated)?;
                if remote_change.has_remote() {
                    db.enqueue(
                        "labels",
                        &uid,
                        now(),
                        &serde_json::to_string(&remote_change)?,
                    )?;
                }
            }
            Ok(())
        })
    }
    pub fn overlay_pending(&self, uid: &str, labels: &mut Vec<String>) -> Result<()> {
        let mut st = self
            .conn
            .prepare_cached("SELECT data FROM work WHERE uid=? AND kind='labels' ORDER BY id")?;
        for item in st.query_map([uid], |r| r.get::<_, String>(0))? {
            serde_json::from_str::<Delta>(&item?)?.apply(labels);
        }
        Ok(())
    }
    pub fn wake_snoozed(&self, remote: bool) -> Result<usize> {
        let ids = self.ids("SELECT id FROM mail WHERE snooze>0 AND snooze<=?", [now()])?;
        let mut d = Delta::new(&["INBOX"], &["SNOOZED"]);
        d.snooze = Some(0);
        if !ids.is_empty() {
            self.modify(&ids, &d, remote)?;
        }
        Ok(ids.len())
    }
    /// Saving typed changes can race the completion of an explicit Gmail
    /// upload. Read the link under the same write lock so neither side can
    /// regress a version or replace newer text.
    pub fn save_edited_draft(&self, draft: &mut Draft) -> Result<()> {
        self.transaction(|db| {
            let link = db.conn.query_row(
                "SELECT json_extract(data,'$.gmail_id'),json_extract(data,'$.gmail_version') FROM drafts WHERE id=?",
                [&draft.id],
                |row| Ok((row.get::<_,Option<String>>(0)?, row.get::<_,Option<String>>(1)?)),
            ).optional()?;
            if let Some((id, version)) = link {
                draft.gmail_id = id.unwrap_or_default();
                draft.gmail_version = version.unwrap_or_default();
            }
            db.save_draft(draft)
        })
    }
    pub fn save_draft(&self, draft: &Draft) -> Result<()> {
        ensure!(!draft.id.is_empty(), "草稿编号缺失");
        self.transaction(|db| {
            let updated = now();
            db.conn.execute(
                "INSERT OR REPLACE INTO drafts VALUES(?,?,?)",
                params![draft.id, updated, serde_json::to_string(draft)?],
            )?;
            // A local draft has its own row for search, never a remote UID.
            // Only filenames are indexed, without reading the selected files.
            let uid = format!("local:draft:{}", draft.id);
            let settings = db.settings()?;
            let sender = if settings.account == "local" {
                settings
                    .aliases
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "本机草稿".into())
            } else {
                settings.account
            };
            let parts = draft
                .files
                .iter()
                .filter_map(|p| {
                    Some(Part {
                        name: crate::mime::safe_name(&p.file_name()?.to_string_lossy()),
                        mime: crate::mime::content_type(p).into(),
                        ..Part::default()
                    })
                })
                .collect();
            let labels = db
                .conn
                .query_row("SELECT labels FROM mail WHERE uid=?", [&uid], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?
                .map(|raw| serde_json::from_str(&raw))
                .transpose()?
                .unwrap_or_else(|| vec!["DRAFT".to_string()]);
            let search = Message {
                thread: uid.clone(),
                uid,
                ts: updated,
                size: (draft.body.len() + draft.subject.len()) as u64,
                from: sender,
                to: draft.to.clone(),
                cc: draft.cc.clone(),
                bcc: draft.bcc.clone(),
                subject: draft.subject.clone(),
                text: draft.body.clone(),
                parts,
                labels,
                ..Message::default()
            };
            db.write(&search)?;
            Ok(())
        })
    }
    pub fn link_draft(&self, id: &str, remote: &str, version: &str) -> Result<()> {
        let result = self.conn.execute(
            "UPDATE drafts SET data=json_set(data,'$.gmail_id',?,'$.gmail_version',?) WHERE id=?",
            params![remote, version, id],
        )?;
        ensure!(result == 1, "本地草稿已移除，请刷新 Gmail 草稿");
        Ok(())
    }
    pub fn discard_draft(&self, id: &str) -> Result<()> {
        self.transaction(|db| {
            db.conn.execute("DELETE FROM drafts WHERE id=?", [id])?;
            db.remove(&format!("local:draft:{id}"))
        })
    }
    pub fn drafts(&self) -> Result<Vec<Draft>> {
        self.conn.prepare("SELECT d.data FROM drafts d LEFT JOIN mail m ON m.uid=('local:draft:'||d.id) WHERE (COALESCE(m.flags,0)&?)=0 ORDER BY d.updated DESC")?.query_map([bits::HIDDEN],|r|r.get::<_,String>(0))?
            .map(|row|Ok(serde_json::from_str(&row?)?)).collect()
    }
    pub fn enqueue(&self, kind: &str, uid: &str, due: i64, data: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO work(kind,uid,due,data) VALUES(?,?,?,?)",
            params![kind, uid, due, data],
        )?;
        Ok(self.conn.last_insert_rowid())
    }
    pub fn remember_query(&self, q: &str) -> Result<()> {
        if !q.trim().is_empty() {
            self.conn.execute(
                "INSERT OR REPLACE INTO queries VALUES(?,?)",
                params![q, now()],
            )?;
            self.conn.execute("DELETE FROM queries WHERE rowid NOT IN (SELECT rowid FROM queries ORDER BY last_used DESC,rowid DESC LIMIT 50)",[])?;
        }
        Ok(())
    }
    pub fn suggestions(&self, q: &str, contacts: bool) -> Result<Vec<String>> {
        let sql = if contacts {
            "SELECT address FROM contacts WHERE instr(lower(address||' '||name),?)>0 ORDER BY uses DESC,last_seen DESC LIMIT 6"
        } else {
            "SELECT query FROM queries WHERE instr(lower(query),?)>0 ORDER BY last_used DESC,rowid DESC LIMIT 6"
        };
        Ok(self
            .conn
            .prepare_cached(sql)?
            .query_map([q.to_lowercase()], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn label_color(&self, id: &str) -> Result<String> {
        Ok(self
            .conn
            .query_row("SELECT color FROM label_defs WHERE uid=?", [id], |r| {
                r.get(0)
            })?)
    }
    pub fn save_label(
        &self,
        id: &str,
        name: &str,
        color: &str,
        apply: &[i64],
        remote: bool,
    ) -> Result<()> {
        ensure!(
            !id.is_empty() && bits::label(&id.to_lowercase()) == bits::USER,
            "无法修改系统标签"
        );
        ensure!(
            !name.split('/').any(|s| s.trim().is_empty()) && !name.chars().any(char::is_control),
            "请填写完整的标签名称"
        );
        self.transaction(|db| {
            let used = db.labels()?.iter().any(|(uid, other)| uid != id && name.to_lowercase()==other.to_lowercase());
            ensure!(!used, "标签名称已存在");
            db.conn.execute("INSERT INTO label_defs VALUES(?,?,?) ON CONFLICT(uid) DO UPDATE SET name=excluded.name,color=CASE WHEN excluded.color='' THEN color ELSE excluded.color END",
                params![id,name,color])?;
            db.set("label_revision", &unique())?;
            db.modify(apply, &Delta::new(&[id],&[]), remote)
        })
    }
    pub fn check_remove_label(&self, id: &str) -> Result<()> {
        ensure!(
            bits::label(&id.to_lowercase()) == bits::USER
                && self.labels()?.iter().any(|(k, _)| k == id),
            "请先选择自定义标签"
        );
        ensure!(
            !self.settings()?.filters.iter().any(|f| f
                .changes
                .add
                .iter()
                .chain(&f.changes.remove)
                .any(|s| s == id)),
            "此标签有过滤器在使用，请先移除关联的过滤器"
        );
        Ok(())
    }
    pub fn remove_label(&self, id: &str) -> Result<()> {
        self.transaction(|db| {
            db.check_remove_label(id)?;
            let ids = db.ids("SELECT mail FROM tags WHERE tag=?", [id.to_lowercase()])?;
            // Gmail already removed the label from its messages. Do not send
            // a second modify request, or replay a pending add after deletion.
            db.modify(&ids, &Delta::new(&[], &[id]), false)?;
            let pending = db
                .conn
                .prepare("SELECT id,data FROM work WHERE kind='labels'")?
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (row, raw) in pending {
                let mut change: Delta = serde_json::from_str(&raw)?;
                if !change.add.iter().chain(&change.remove).any(|s| s == id) {
                    continue;
                }
                change.add.retain(|s| s != id);
                change.remove.retain(|s| s != id);
                if change.has_remote() {
                    db.conn.execute(
                        "UPDATE work SET data=? WHERE id=?",
                        params![serde_json::to_string(&change)?, row],
                    )?;
                } else {
                    db.conn.execute("DELETE FROM work WHERE id=?", [row])?;
                }
            }
            db.conn
                .execute("DELETE FROM label_defs WHERE uid=?", [id])?;
            db.set("label_revision", &unique())
        })
    }
    pub fn labels(&self) -> Result<Vec<(String, String)>> {
        Ok(self
            .conn
            .prepare("SELECT uid,name FROM label_defs ORDER BY name COLLATE NOCASE")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
}

impl Store {
    pub fn latest_card(&self, key: &str) -> Result<Option<(i64, crate::cards::Card)>> {
        let mut stmt=self.conn.prepare_cached(
            "SELECT c.mail,c.data FROM cards c JOIN mail m ON m.id=c.mail WHERE c.key=? AND (m.flags & ?)=0 ORDER BY m.ts DESC,m.id DESC LIMIT 64")?;
        let mut rows = stmt.query(params![key, bits::HIDDEN])?;
        let Some(first) = rows.next()? else {
            return Ok(None);
        };
        let id = first.get::<_, i64>(0)?;
        let mut card: crate::cards::Card = serde_json::from_str(&first.get::<_, String>(1)?)?;
        while let Some(row) = rows.next()? {
            let older = serde_json::from_str(&row.get::<_, String>(1)?)?;
            card.fill_missing(&older);
        }
        Ok(Some((id, card)))
    }
    /// Change the reminder record only if it still has the value we read.
    /// A user's concurrent cancellation takes priority over a sync.
    pub fn reminder_changes(&self, at: i64) -> Result<Vec<(String, Option<i64>)>> {
        let reminders = self
            .conn
            .prepare_cached("SELECT key,ts FROM reminders")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut changed = vec![];
        for (key, old) in reminders {
            let revised = self
                .latest_card(&key)?
                .and_then(|(_, c)| c.due)
                .filter(|ts| *ts > at);
            let updates = match revised {
                Some(t) if t == old => continue,
                Some(t) => self.conn.execute(
                    "UPDATE reminders SET ts=? WHERE key=? AND ts=?",
                    params![t, &key, old],
                )?,
                None => self.conn.execute(
                    "DELETE FROM reminders WHERE key=? AND ts=?",
                    params![&key, old],
                )?,
            };
            if updates > 0 {
                changed.push((key, revised));
            }
        }
        Ok(changed)
    }
    pub fn toggle_reminder(&self, key: &str, due: i64) -> Result<bool> {
        self.transaction(|db| {
            if db
                .conn
                .execute("DELETE FROM reminders WHERE key=?", [key])?
                > 0
            {
                return Ok(false);
            }
            ensure!(
                db.latest_card(key)?.and_then(|(_, c)| c.due) == Some(due) && due > now(),
                "请刷新邮件，提醒时间已变更"
            );
            db.conn
                .execute("INSERT INTO reminders VALUES(?,?)", params![key, due])?;
            Ok(true)
        })
    }
}

#[derive(Debug, Clone)]
pub struct Subscription {
    pub id: i64,
    pub sender: String,
    pub address: String,
    pub count: usize,
    pub ts: i64,
}
impl Store {
    pub fn subscriptions(&self) -> Result<Vec<Subscription>> {
        let mut query = self.conn.prepare(
            "SELECT id,sender,address,num,ts FROM (
            SELECT m.id,m.sender,a.address,m.ts,count(*) OVER (PARTITION BY a.address) AS num,
             row_number() OVER (PARTITION BY a.address ORDER BY m.ts DESC,m.id DESC) AS recency
            FROM mail m JOIN addresses a ON a.mail=m.id AND a.role='from'
            WHERE (m.flags & ?1)=?2
        ) WHERE recency=1 ORDER BY num DESC,ts DESC",
        )?;
        let rows = query.query_map(
            params![
                bits::SUBSCRIPTION | bits::HIDDEN | bits::SENT | bits::DRAFT,
                bits::SUBSCRIPTION
            ],
            |r| {
                Ok(Subscription {
                    id: r.get(0)?,
                    sender: r.get(1)?,
                    address: r.get(2)?,
                    count: r.get(3)?,
                    ts: r.get(4)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

impl Store {
    pub fn accept_card(&self, id: i64, mut card: crate::cards::Card) -> Result<()> {
        self.transaction(|db| {
            let mut msg = db.message(id)?;
            card.scope(&msg.from, &msg.uid);
            ensure!(
                msg.cards.len() < 24 && !msg.cards.iter().any(|c| c.key == card.key),
                "此邮件已有相同卡片或达到卡片上限"
            );
            db.conn.execute(
                "INSERT INTO cards VALUES(?,?,?,?)",
                params![id, &card.key, serde_json::to_string(&card)?, card.due],
            )?;
            msg.cards.push(card);
            // Never replace MIME parts when annotating a stored message.
            db.conn.execute(
                "UPDATE content SET data=? WHERE id=?",
                params![serde_json::to_string(&msg)?, id],
            )?;
            db.conn.execute(
                "UPDATE mail SET flags=flags|? WHERE id=?",
                params![msg.metadata_flags(), id],
            )?;
            Ok(())
        })
    }
}
