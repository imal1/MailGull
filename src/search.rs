pub(crate) mod frequent;

// SQLite's unicode61 groups a whole Han sentence into one token. Retain
// the position of each character so phrases work on one or more Hanzi.
pub fn tokens(s: &str) -> String {
    let mut text = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    let mut digit = false;
    while let Some(ch) = chars.next() {
        let decimal = ch == '.' && digit && chars.peek().is_some_and(char::is_ascii_digit);
        digit = ch.is_ascii_digit();
        // unicode61 treats private-use codepoints as token characters. A
        // decimal point between digits belongs to the same numeric token.
        if decimal {
            text.push('\u{e000}');
            continue;
        }
        if matches!(ch as u32,0x3400..=0x9fff|0xf900..=0xfaff|0x3040..=0x30ff|0x20000..=0x323af) {
            text.push(' ');
            text.push(ch);
            text.push(' ');
        } else if matches!(ch, '\0' | '\u{e000}') {
            text.push(' ')
        } else {
            text.push(ch)
        }
    }
    text
}

use crate::{
    model::{STARS, Settings, Summary, bits::*},
    query::{self, Expr},
    store::Store,
};
use anyhow::{Result, bail, ensure};
use rusqlite::{Row, params};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

#[derive(Clone, Copy, Default)]
struct Record {
    tid: usize,
    ts: i64,
    bytes: u64,
    flags: u64,
    color: u8,
    opens: u8,
    participant: usize,
}
#[derive(Debug, Clone, Default)]
struct Mask(Vec<u64>);
impl Mask {
    fn empty(len: usize) -> Self {
        Self(vec![0; len.div_ceil(64)])
    }
    fn set(&mut self, id: usize) {
        if let Some(word) = self.0.get_mut(id >> 6) {
            *word |= 1 << (id & 63);
        }
    }
    fn has(&self, id: usize) -> bool {
        self.0
            .get(id >> 6)
            .is_some_and(|w| w & (1 << (id & 63)) != 0)
    }
    fn merge(&mut self, other: &Self, or: bool) {
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            if or {
                *a |= *b;
            } else {
                *a &= *b;
            }
        }
    }
    fn minus(&mut self, other: &Self) {
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a &= !*b;
        }
    }
    fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(i, &w)| {
            let mut word = w;
            std::iter::from_fn(move || {
                if word == 0 {
                    None
                } else {
                    let bit = word.trailing_zeros() as usize;
                    word &= word - 1;
                    Some(i * 64 + bit)
                }
            })
        })
    }
}

#[derive(Default)]
pub struct Index {
    rows: Vec<Record>,
    counts: Vec<usize>,
    participants: HashMap<String, usize>,
    reads: Vec<u32>,
    revision: i64,
    rebuilt: String,
    cache: RefCell<VecDeque<(String, Mask)>>,
    cancelled: Option<(Arc<AtomicU64>, u64)>,
    in_match: Arc<AtomicBool>,
}
#[derive(Debug, Default, Clone)]
pub struct Page {
    pub rows: Vec<Summary>,
    pub total: usize,
    pub matched: usize,
    pub offset: usize,
    pub highlights: Vec<String>,
}
#[derive(Debug, Copy, Clone, PartialEq, Default)]
pub enum Sort {
    #[default]
    Recent,
    Relevant,
}
struct Scope<'a> {
    db: &'a Store,
    settings: Settings,
    all: Mask,
    visible: Mask,
}

const METADATA_SELECT: &str = "SELECT m.id,m.tid,m.ts,m.bytes,m.flags,m.star,t.opens,m.sender FROM mail m JOIN threads t USING(tid)";
impl Index {
    pub fn load(db: &Store) -> Result<Self> {
        let mut index = Self::default();
        db.read_transaction(|db| {
            index.refresh(db)?;
            Ok(())
        })?;
        Ok(index)
    }
    pub fn cancel_when_changed(
        &mut self,
        db: &mut Store,
        serial: Arc<AtomicU64>,
        expected: u64,
    ) -> Result<()> {
        // Install the hook before borrowing the connection for the read transaction.
        let active = self.in_match.clone();
        let generation = serial.clone();
        db.conn.progress_handler(
            4096,
            Some(move || {
                active.load(Ordering::Relaxed) && generation.load(Ordering::Acquire) != expected
            }),
        )?;
        self.cancelled = Some((serial, expected));
        Ok(())
    }
    fn check(&self) -> Result<()> {
        if let Some((generation, want)) = &self.cancelled {
            ensure!(generation.load(Ordering::Acquire) == *want, "查询已取消");
        }
        Ok(())
    }
    fn insert(&mut self, r: &Row<'_>) -> rusqlite::Result<()> {
        let id = r.get::<_, usize>(0)?;
        let sender = crate::model::email(r.get_ref(7)?.as_str().unwrap_or_default());
        let participant = if let Some(&idx) = self.participants.get(sender) {
            idx
        } else {
            let idx = self.reads.len();
            self.reads.push(0);
            self.participants.insert(sender.to_owned(), idx);
            idx
        };
        let row = Record {
            tid: r.get(1)?,
            ts: r.get(2)?,
            bytes: r.get(3)?,
            flags: r.get(4)?,
            color: r.get(5)?,
            opens: r.get(6)?,
            participant,
        };
        if row.flags & HIDDEN == 0 && !sender.is_empty() {
            self.reads[participant] = self.reads[participant].saturating_add(u32::from(row.opens));
        }
        if self.rows.len() <= id {
            self.rows.resize(id + 1, Record::default());
        }
        if self.counts.len() <= row.tid {
            self.counts.resize(row.tid + 1, 0);
        }
        self.rows[id] = row;
        self.counts[row.tid] += 1;
        Ok(())
    }
    pub fn refresh(&mut self, db: &Store) -> Result<()> {
        let rebuild_id = db.get("rebuilt")?.unwrap_or_default();
        let (first,last):(i64,i64)=db.conn.query_row("SELECT COALESCE((SELECT min(seq) FROM changed),0),COALESCE((SELECT max(seq) FROM changed),0)",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
        if self.rows.is_empty()
            || self.rebuilt != rebuild_id
            || first > self.revision + 1
            || last - self.revision > 2000
        {
            self.rows.clear();
            self.counts.clear();
            self.reads.clear();
            self.participants.clear();
            self.cache.get_mut().clear();
            let mut st = db.conn.prepare("SELECT m.id,m.tid,m.ts,m.bytes,m.flags,m.star,t.opens,m.sender FROM mail m INDEXED BY search_meta JOIN threads t USING(tid)")?;
            let mut result = st.query([])?;
            while let Some(row) = result.next()? {
                self.insert(row)?;
            }
            self.rebuilt = rebuild_id;
        } else if self.revision != last {
            self.cache.get_mut().clear();
            let mut st = db
                .conn
                .prepare_cached(&format!("{METADATA_SELECT} WHERE m.id=?"))?;
            for id in db.ids(
                "SELECT DISTINCT mail FROM changed WHERE seq>?",
                [self.revision],
            )? {
                if let Some(old) = self.rows.get_mut(id as usize)
                    && old.tid > 0
                {
                    self.counts[old.tid] -= 1;
                    if old.flags & HIDDEN == 0 {
                        self.reads[old.participant] =
                            self.reads[old.participant].saturating_sub(u32::from(old.opens));
                    }
                    *old = Record::default();
                }
                let mut rows = st.query([id])?;
                if let Some(row) = rows.next()? {
                    self.insert(row)?;
                }
            }
        }
        self.revision = last;
        Ok(())
    }
    fn select(&self, f: impl Fn(&Record) -> bool) -> Mask {
        let mut mask = Mask::empty(self.rows.len());
        for (i, m) in self.rows.iter().enumerate() {
            if m.tid != 0 && f(m) {
                mask.set(i);
            }
        }
        mask
    }
    fn via_sql(&self, db: &Store, sql: &str, p: impl rusqlite::Params) -> Result<Mask> {
        let mut mask = Mask::empty(self.rows.len());
        let mut st = db.conn.prepare_cached(sql)?;
        let mut rows = st.query(p)?;
        let mut seen = 0;
        while let Some(row) = rows.next()? {
            mask.set(row.get::<_, usize>(0)?);
            seen += 1;
            if seen % 1024 == 0 {
                self.check()?;
            }
        }
        Ok(mask)
    }
    // A mailbox with a popular alias can match nearly every letter. Cache
    // the position mask, never the query result, ranking or displayed rows.
    // refresh() clears these masks on every change to the mail index.
    fn cached(&self, key: String, load: impl FnOnce() -> Result<Mask>) -> Result<Mask> {
        if let Some((_, mask)) = self.cache.borrow().iter().find(|(k, _)| k == &key) {
            return Ok(mask.clone());
        }
        let mask = load()?;
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= 64 {
            cache.pop_front();
        }
        cache.push_back((key, mask.clone()));
        Ok(mask)
    }
    fn fts_query(
        &self,
        db: &Store,
        key: &str,
        fragment: &str,
        ordered: Option<usize>,
    ) -> Result<Mask> {
        let field = match key {
            "from" => "sender:",
            "to" => "recipients:",
            "cc" => "cc:",
            "bcc" => "bcc:",
            "filename" => "files:",
            "body" => "body:",
            "subject" => "subject:",
            _ => "",
        };
        let term = format!("{field}{fragment}");
        let cache_key = if ordered.is_some() {
            format!("ordered {term}")
        } else {
            term.clone()
        };
        self.cached(cache_key, || {
            if let Some(distance) = ordered {
                self.via_sql(
                db,
                "SELECT rowid FROM search WHERE search MATCH ?1 AND mailgull_ordered(search,?2)",
                params![&term, distance],
            )
            } else if matches!(key, "" | "subject")
                && let Some(mask) = frequent::lookup(self, db, fragment, key == "subject")?
            {
                Ok(mask)
            } else if key == "subject" {
                // Avoid scanning high-frequency body postings for the title bonus.
                self.via_sql(
                    db,
                    "SELECT rowid FROM subject_search WHERE subject_search MATCH ?",
                    [fragment],
                )
            } else {
                self.via_sql(db, "SELECT rowid FROM search WHERE search MATCH ?", [&term])
            }
        })
    }
    fn text(&self, db: &Store, k: &str, v: &str) -> Result<Mask> {
        self.fts_query(db, k, &phrase(v), None)
    }
    fn eval(&self, sc: &Scope, expr: &Expr, thread_wide: bool) -> Result<Mask> {
        self.check()?;
        match expr {
            Expr::All => Ok(sc.all.clone()),
            Expr::Not(child) => {
                let mut r = sc.all.clone();
                r.minus(&self.eval(sc, child, false)?);
                Ok(r)
            }
            Expr::And(items) | Expr::Or(items) => {
                let or = matches!(expr, Expr::Or(_));
                let mut result = if or {
                    Mask::empty(self.rows.len())
                } else {
                    sc.all.clone()
                };
                for item in items {
                    let mut part = self.eval(sc, item, thread_wide)?;
                    // Gmail finds a conversation even when different letters satisfy
                    // separate positive text terms. Negative state stays per message.
                    if thread_wide && !or && item.conversation_text() {
                        part.merge(&sc.visible, false);
                        let mut threads = Mask::empty(self.counts.len());
                        for id in part.iter() {
                            threads.set(self.rows[id].tid);
                        }
                        part = self.select(|row| threads.has(row.tid));
                    }
                    result.merge(&part, or);
                }
                Ok(result)
            }
            Expr::Term(k, value) => self.condition(sc, k, value),
            Expr::Near {
                field,
                left,
                right,
                distance,
                ordered,
            } => {
                let fragment = format!("NEAR({} {}, {})", phrase(left), phrase(right), distance);
                self.fts_query(sc.db, field, &fragment, ordered.then_some(*distance))
            }
        }
    }
    fn address(&self, db: &Store, role: &str, mailbox: &str) -> Result<Mask> {
        self.cached(format!("address\0{role}\0{mailbox}"), || {
            let mut result = Mask::empty(self.rows.len());
            let mut stmt = db.conn.prepare_cached(
                "SELECT block,word FROM address_masks WHERE role=? AND address=?",
            )?;
            let mut matches = stmt.query(params![role, mailbox])?;
            while let Some(row) = matches.next()? {
                let block = row.get::<_, usize>(0)?;
                if let Some(word) = result.0.get_mut(block) {
                    *word = row.get::<_, i64>(1)? as u64;
                }
            }
            Ok(result)
        })
    }
    fn condition(&self, sc: &Scope, k: &str, value: &str) -> Result<Mask> {
        let v = value.trim().to_lowercase();
        let has = |flag: u64| self.select(|m| m.flags & flag != 0);
        let missing = |flag: u64| self.select(|m| m.flags & flag == 0);
        let db = sc.db;
        Ok(match k {
            "from" | "to" | "cc" | "bcc" | "deliveredto" => {
                let mut choices = vec![value];
                if v == "me"
                    || sc.settings.account.eq_ignore_ascii_case(value)
                    || sc
                        .settings
                        .aliases
                        .iter()
                        .any(|a| a.eq_ignore_ascii_case(value))
                {
                    choices = vec![&sc.settings.account];
                    choices.extend(sc.settings.aliases.iter().map(String::as_str));
                }
                let mut mask = Mask::empty(self.rows.len());
                for a in choices {
                    let mailbox = crate::model::email(a.trim())
                        .trim_matches(['<', '>'])
                        .to_lowercase();
                    let part = if crate::mime::validate_address(&mailbox) {
                        self.address(db, k, &mailbox)?
                    } else if k == "deliveredto" {
                        self.header(db, "delivered-to", a)?
                    } else {
                        self.text(db, k, a)?
                    };
                    mask.merge(&part, true);
                }
                mask
            }
            "in" | "is" | "label" => match v.as_str() {
                "anywhere" => sc.all.clone(),
                "all" | "allmail" | "all-mail" => missing(HIDDEN),
                "archive" | "archived" => missing(INBOX | TRASH | SPAM | DRAFT | SENT | SNOOZED),
                "read" => missing(UNREAD),
                "unimportant" => missing(IMPORTANT),
                "unstarred" => missing(STAR),
                "bin" => has(TRASH),
                "unread" => has(UNREAD),
                _ => {
                    let flag = crate::model::bits::label(&v);
                    if flag != USER && flag != 0 {
                        has(flag)
                    } else {
                        let mut labels = vec![v.clone()];
                        for (uid, name) in db.labels()? {
                            let name = name.to_lowercase();
                            if name == v || name.replace(' ', "-") == v {
                                labels.push(uid.to_lowercase());
                            }
                        }
                        let mut matched = Mask::empty(self.rows.len());
                        for key in labels {
                            matched.merge(
                                &self.via_sql(db, "SELECT mail FROM tags WHERE tag=?", [key])?,
                                true,
                            );
                        }
                        matched
                    }
                }
            },
            "category" => match v.as_str() {
                "primary" | "personal" => {
                    self.select(|m| m.flags & PERSONAL != 0 || m.flags & CATEGORIES == 0)
                }
                "promotions" => has(PROMO),
                "social" => has(SOCIAL),
                "updates" => has(UPDATES),
                "forums" => has(FORUMS),
                "purchases" => has(PURCHASES),
                "reservations" => has(RESERVATIONS),
                _ => bail!("未知收件箱分类 {value}"),
            },
            "has" => match v.as_str() {
                "attachment" | "attachments" => has(FILE),
                "image" | "images" | "inline-images" => has(IMAGE),
                "drive" => has(DRIVE),
                "spreadsheet" => has(SHEET),
                "document" => has(DOC),
                "presentation" => has(SLIDE),
                "youtube" => has(YOUTUBE),
                "userlabels" => has(USER),
                "nouserlabels" => missing(USER),
                "calendar" => has(CALENDAR),
                "subscription" => has(SUBSCRIPTION),
                key => {
                    let Some(index) = STARS.iter().position(|s| *s == key) else {
                        bail!("未知 has 条件 {value}")
                    };
                    self.select(|m| m.flags & STAR != 0 && usize::from(m.color) == index)
                }
            },
            "after" | "newer" | "before" | "older" | "newer_than" | "older_than" => {
                let ts = query::date(&v, k.ends_with("_than"), chrono::Local::now())?;
                let earlier = matches!(k, "before" | "older" | "older_than");
                self.select(|m| if earlier { m.ts < ts } else { m.ts >= ts })
            }
            "larger" | "size" | "smaller" => {
                let bytes = query::size(&v)?;
                self.select(|m| {
                    if k == "smaller" {
                        m.bytes < bytes
                    } else {
                        m.bytes > bytes
                    }
                })
            }
            "list" if v.contains('@') => {
                // RFC 2919 uses <list-name.host> while Gmail accepts a mailbox.
                let list = v.trim_matches(['<', '>']);
                let mut matches = self.address(db, "list", list)?;
                matches.merge(
                    &self.address(db, "list", &list.replacen('@', ".", 1))?,
                    true,
                );
                matches
            }
            "list" => self.header(db, "list-id", &v)?,
            "header" => {
                let (name, value) = v.split_once(':').unwrap_or((&v, ""));
                self.header(db, name, value)?
            }
            "rfc822msgid" => self.via_sql(
                db,
                "SELECT id FROM mail WHERE rfc_id=? COLLATE NOCASE",
                [v.trim_matches(['<', '>'])],
            )?,
            _ => self.text(db, k, value)?,
        })
    }
    fn header(&self, db: &Store, name: &str, value: &str) -> Result<Mask> {
        self.via_sql(
            db,
            "SELECT mail FROM headers WHERE name=? AND instr(value,?)>0",
            params![name.to_lowercase(), value.to_lowercase()],
        )
    }
    fn matching(&self, db: &Store, expr: &Expr, thread_wide: bool) -> Result<Mask> {
        let all = self.select(|_| true);
        let visible = if expr.include_hidden() {
            all.clone()
        } else {
            self.select(|r| r.flags & HIDDEN == 0)
        };
        let scope = Scope {
            db,
            all,
            visible,
            settings: db.settings()?,
        };
        // A header scan with no matches can run many SQLite steps before
        // yielding a row. Interrupt only this read, outside metadata refresh.
        self.in_match.store(true, Ordering::Relaxed);
        let matching = self.eval(&scope, expr, thread_wide);
        self.in_match.store(false, Ordering::Relaxed);
        let mut result = matching?;
        result.merge(&scope.visible, false);
        Ok(result)
    }
    pub fn matching_ids(&mut self, db: &Store, text: &str) -> Result<Vec<i64>> {
        db.read_transaction(|db| {
            self.refresh(db)?;
            Ok(self
                .matching(db, &query::parse(text)?, false)?
                .iter()
                .map(|i| i as i64)
                .collect())
        })
    }
    pub fn page(
        &mut self,
        db: &Store,
        text: &str,
        sort: Sort,
        offset: usize,
        limit: usize,
    ) -> Result<Page> {
        db.read_transaction(|db| {
            self.check()?;
            self.refresh(db)?;
            let expr = query::parse(text)?;
            let mut highlights = Vec::new();
            expr.highlights(&mut highlights);
            let result = self.matching(db, &expr, true)?;
            let mut subject_hits = Mask::empty(self.rows.len());
            if sort == Sort::Relevant {
                let mut keywords = Vec::new();
                expr.title_terms(&mut keywords);
                for word in keywords.into_iter().take(4) {
                    self.check()?;
                    subject_hits.merge(&self.text(db, "subject", word)?, true);
                }
            }
            let mut best = vec![0usize; self.counts.len()];
            let mut matched = 0;
            let mut threads = Vec::new();
            // Rank by a deterministic local score. Rank every matching thread
            // before selecting the first page, never truncate the candidate set.
            let score = |id: usize| {
                let row = self.rows[id];
                let bonus = if sort == Sort::Relevant {
                    ((row.flags & IMPORTANT != 0) as i64 * 14
                        + (row.flags & STAR != 0) as i64 * 7
                        + (row.flags & UNREAD != 0) as i64 * 2
                        + i64::from(row.opens.min(20))
                        + i64::from(
                            self.reads[row.participant]
                                .saturating_add(1)
                                .ilog2()
                                .min(10),
                        )
                        + i64::from(subject_hits.has(id)) * 28)
                        * 86400
                } else {
                    0
                };
                (row.ts.saturating_add(bonus), row.ts, id)
            };
            for id in result.iter() {
                if matched % 4096 == 0 {
                    self.check()?;
                }
                matched += 1;
                let tid = self.rows[id].tid;
                if best[tid] == 0 {
                    threads.push(tid);
                    best[tid] = id;
                } else if score(id) > score(best[tid]) {
                    best[tid] = id;
                }
            }
            self.check()?;
            let total = threads.len();
            let cmp = |a: &usize, b: &usize| score(best[*b]).cmp(&score(best[*a]));
            let top = offset.saturating_add(limit);
            if top < total {
                threads.select_nth_unstable_by(top, cmp);
                threads.truncate(top);
            }
            threads.sort_unstable_by(cmp);
            let mut rows = Vec::with_capacity(threads.len().min(limit));
            for &tid in threads.iter().skip(offset) {
                let mut summary = db.summary(best[tid] as i64, self.counts[tid])?;
                if summary.count > 1 {
                    db.complete_summary(&mut summary, expr.include_hidden())?;
                }
                rows.push(summary);
            }
            Ok(Page {
                rows,
                total,
                matched,
                offset,
                highlights,
            })
        })
    }
    pub fn mail_count(&self) -> usize {
        self.counts.iter().sum()
    }
}
fn phrase(s: &str) -> String {
    format!("\"{}\"", tokens(s).replace('"', "\"\""))
}
