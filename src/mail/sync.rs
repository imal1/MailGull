use super::{
    Client, Receive, credentials,
    imap::{Folder, Imap, Meta},
    pop::Pop,
};
use crate::{mime, model::*, search::Index, store::Store};
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Debug)]
pub struct Stats {
    pub checked: usize,
    pub added: usize,
    pub full: bool,
    pub skipped: usize,
}
impl From<crate::gmail::SyncStats> for Stats {
    fn from(v: crate::gmail::SyncStats) -> Self {
        Self {
            checked: v.checked,
            added: v.added,
            full: v.full,
            skipped: 0,
        }
    }
}

fn message(raw: Vec<u8>) -> Result<Message> {
    ensure!(
        !raw.is_empty() && raw.len() <= mime::MAIL_LIMIT,
        "邮件内容为空或超过限制"
    );
    if let Ok(m) = mime::parse(&raw) {
        return Ok(m);
    }
    Ok(Message {
        ts: now(),
        size: raw.len() as u64,
        subject: "无法解析的邮件".into(),
        text: "已保留原始邮件，可另存为 EML。".into(),
        parts: vec![Part {
            name: "原始邮件.eml".into(),
            mime: "message/rfc822".into(),
            size: raw.len(),
            data: raw,
            ..Part::default()
        }],
        ..Message::default()
    })
}
fn pending_rules(db: &Store, id: i64, enabled: bool) -> Result<()> {
    if enabled {
        db.conn
            .execute("INSERT OR IGNORE INTO incoming_rules VALUES(?)", [id])?;
    }
    Ok(())
}
fn apply_rules(db: &Store, imap: bool) -> Result<()> {
    if !db
        .conn
        .query_row("SELECT EXISTS(SELECT 1 FROM incoming_rules)", [], |r| {
            r.get::<_, bool>(0)
        })?
    {
        return Ok(());
    }
    db.transaction(|db| {
        let added: BTreeSet<_> = db
            .ids("SELECT mail FROM incoming_rules", [])?
            .into_iter()
            .collect();
        let mut changes = vec![];
        let mut index = Index::default();
        for rule in db.settings()?.filters {
            let mut ids = index.matching_ids(db, &rule.query)?;
            ids.retain(|id| added.contains(id));
            if !ids.is_empty() {
                changes.push((ids, rule.changes))
            }
        }
        for (ids, delta) in changes {
            db.modify(&ids, &delta, imap)?;
        }
        db.conn.execute("DELETE FROM incoming_rules", [])?;
        Ok(())
    })
}

fn pop_sync(
    db: &Store,
    client: &Client,
    stats: &mut Stats,
    progress: &mut impl FnMut(usize) -> bool,
) -> Result<()> {
    let mut pop = Pop::login(&client.login(false))?;
    let source = client.cfg.source();
    let mut can_top = true;
    let mut copies: BTreeMap<String, u32> = BTreeMap::new();
    let rules = !db.settings()?.filters.is_empty();
    for item in pop.entries()? {
        ensure!(progress(stats.checked), "同步已取消");
        if item.size > mime::MAIL_LIMIT {
            stats.skipped += 1;
            continue;
        }
        let mut retrieved = None;
        let key = if let Some(uid) = item.uid {
            format!("uidl:{uid}")
        } else {
            // UIDL is optional. Preserve duplicate headers by occurrence and
            // fall back to content fingerprints on servers without TOP.
            let headers = if can_top {
                pop.headers(item.seq)?
            } else {
                None
            };
            let part = if let Some(head) = headers {
                format!("top:{}:{:x}", item.size, Sha256::digest(head))
            } else {
                can_top = false;
                let raw = pop.get(item.seq)?;
                let name = format!("raw:{:x}", Sha256::digest(&raw));
                retrieved = Some(raw);
                name
            };
            let seq = copies.entry(part.clone()).or_default();
            *seq += 1;
            format!("{part}:{seq}")
        };
        let uid = format!("pop:{source}:{:x}", Sha256::digest(key.as_bytes()));
        if db
            .conn
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM mail WHERE uid=?)")?
            .query_row([&uid], |r| r.get::<_, bool>(0))?
        {
            continue;
        }
        let bytes = if let Some(data) = retrieved {
            data
        } else {
            pop.get(item.seq)?
        };
        let mut m = message(bytes)?;
        m.uid = uid;
        if m.thread.is_empty() {
            m.thread = m.uid.clone()
        }
        m.labels = vec!["INBOX".into(), "UNREAD".into()];
        db.transaction(|db| pending_rules(db, db.upsert(&m)?, rules))?;
        stats.checked += 1;
        stats.added += 1;
        if stats.checked.is_multiple_of(128) {
            apply_rules(db, false)?
        }
    }
    pop.quit();
    Ok(())
}

fn add(labels: &mut Vec<String>, tag: &str) {
    if !labels.iter().any(|v| v == tag) {
        labels.push(tag.to_owned())
    }
}
fn set_state(labels: &mut Vec<String>, state: u8) {
    labels.retain(|t| !matches!(t.as_str(), "UNREAD" | "STARRED" | "DRAFT"));
    if state & 1 == 0 {
        add(labels, "UNREAD")
    }
    if state & 2 != 0 {
        add(labels, "STARRED")
    }
    if state & 4 != 0 {
        add(labels, "DRAFT")
    }
}
fn add_role(labels: &mut Vec<String>, role: &str) {
    if !matches!(role, "ALL" | "ARCHIVE") {
        add(labels, role)
    }
}

/// Update metadata without touching MIME or FTS. Only remote transitions are
/// projected, so a server without MOVE does not undo a local archive on a poll.
pub(super) fn reflect(
    db: &Store,
    id: i64,
    state: Option<u8>,
    joined: Option<&str>,
    left: Option<&str>,
) -> Result<()> {
    let (uid, previous): (String, String) =
        db.conn
            .query_row("SELECT uid,labels FROM mail WHERE id=?", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
    let current: Vec<String> = serde_json::from_str(&previous)?;
    let mut tags = current.clone();
    if let Some(state) = state {
        set_state(&mut tags, state)
    }
    if let Some(role) = joined {
        add_role(&mut tags, role)
    }
    if let Some(role) = left
        && !db.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM imap_items WHERE mail=? AND role=?)",
            params![id, role],
            |r| r.get::<_, bool>(0),
        )?
    {
        tags.retain(|t| t != role);
        // INBOX is scanned first. A move out of Junk/Trash can temporarily
        // have both memberships while missing UIDs are being reconciled.
        if matches!(role, "TRASH" | "SPAM")
            && db.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM imap_items WHERE mail=? AND role='INBOX')",
                [id],
                |r| r.get::<_, bool>(0),
            )?
        {
            add(&mut tags, "INBOX");
        }
    }
    if (state.is_some() || left==Some("DRAFT")) && db.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM imap_items WHERE mail=? AND (role='DRAFT' OR (state&4)!=0))",[id],|r|r.get::<_,bool>(0))?{
        add(&mut tags,"DRAFT");
    }
    db.overlay_pending(&uid, &mut tags)?;
    let hidden = tags.iter().any(|t| matches!(t.as_str(), "TRASH" | "SPAM"));
    if hidden {
        tags.retain(|t| t != "SNOOZED");
    }
    if hidden
        || tags
            .iter()
            .any(|t| matches!(t.as_str(), "SNOOZED" | "MUTED"))
    {
        tags.retain(|t| t != "INBOX");
    }
    let delta = Delta {
        snooze: hidden.then_some(0),
        add: tags
            .iter()
            .filter(|s| !current.contains(s))
            .cloned()
            .collect(),
        remove: current
            .iter()
            .filter(|s| !tags.contains(s))
            .cloned()
            .collect(),
        ..Default::default()
    };
    if !delta.add.is_empty() || !delta.remove.is_empty() {
        db.modify(&[id], &delta, false)?;
    }
    Ok(())
}
struct Bucket<'a> {
    folder: &'a Folder,
    epoch: u32,
    source: &'a str,
    address: &'a str,
    rules: bool,
}
impl Bucket<'_> {
    fn ingest(&self, db: &Store, meta: Meta, raw: Vec<u8>) -> Result<bool> {
        if meta.deleted {
            return Ok(false);
        }
        let hash = format!("{:x}", Sha256::digest(&raw));
        let mut m = message(raw)?;
        let role = &self.folder.role;
        let name = &self.folder.name;
        let from_me = email(&m.from).eq_ignore_ascii_case(self.address);
        db.transaction(|db|{
            // A server-side move/UIDVALIDITY reset can give identical bytes a new UID.
            // Never merge distinct UIDs within the same valid folder.
            let mut old:Option<i64>=db.conn.query_row(
                "SELECT i.mail FROM imap_items i WHERE i.source=?1 AND i.digest=?2
                 AND NOT EXISTS(SELECT 1 FROM imap_items j WHERE j.mail=i.mail AND j.folder=?3 AND j.epoch=?4)
                 LIMIT 1",params![self.source,hash,name,self.epoch],|r|r.get(0)).optional()?;
            if old.is_none() && role=="SENT" && from_me && !m.rfc_id.is_empty(){
                old=db.conn.query_row("SELECT id FROM mail WHERE rfc_id=? AND uid LIKE 'smtp:%' LIMIT 1",[&m.rfc_id],|r|r.get(0)).optional()?;
            }
            let id=if let Some(id)=old{id}else{
                m.uid=format!("imap:{:x}",Sha256::digest(format!("{}\0{}\0{}\0{}",self.source,name,self.epoch,meta.uid)));
                if m.thread.is_empty(){m.thread=m.uid.clone()}
                m.labels.clear();
                set_state(&mut m.labels,meta.state());
                add_role(&mut m.labels,role);
                let id=db.upsert(&m)?;
                pending_rules(db,id,self.rules && role=="INBOX")?;
                id
            };
            db.conn.execute("INSERT INTO imap_items(source,folder,epoch,rid,mail,state,digest,role) VALUES(?,?,?,?,?,?,?,?)",
                params![self.source,name,self.epoch,meta.uid,id,meta.state(),hash,role])?;
            if old.is_some(){
                reflect(db,id,(role!="ALL").then_some(meta.state()),Some(role),None)?;
            }
            Ok(old.is_none()&&role=="INBOX"&&!meta.seen)
        })
    }
}

fn reconcile_removed(db: &Store, source: &str, missing: &[(String, u32, u32)]) -> Result<()> {
    db.transaction(|db|{
        for (folder,epoch,rid) in missing{
            let Some((id,role))=db.conn.prepare_cached("DELETE FROM imap_items WHERE source=? AND folder=? AND epoch=? AND rid=? RETURNING mail,role")?
                .query_row(params![source,folder,epoch,rid],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).optional()? else{continue};
            if db.conn.query_row("SELECT EXISTS(SELECT 1 FROM imap_items WHERE mail=?)",[id],|r|r.get::<_,bool>(0))?{
                reflect(db,id,None,None,Some(&role))?;
            }else{
                let uid:String=db.conn.query_row("SELECT uid FROM mail WHERE id=?",[id],|r|r.get(0))?;
                let pending=db.conn.query_row("SELECT EXISTS(SELECT 1 FROM work WHERE uid=? AND kind='labels')",[&uid],|r|r.get::<_,bool>(0))?;
                if !pending && uid.starts_with("imap:"){db.remove(&uid)?;}
            }
        }
        Ok(())
    })
}

fn imap_sync(
    db: &Store,
    client: &Client,
    stats: &mut Stats,
    progress: &mut impl FnMut(usize) -> bool,
) -> Result<()> {
    let mut server = Imap::login(&client.login(false))?;
    let source = client.cfg.source();
    let rules = !db.settings()?.filters.is_empty();
    let folders = server.folders()?;
    let mut missing = Vec::new();
    let mut complete = Vec::new();
    let mut active = BTreeSet::new();
    for folder in &folders {
        ensure!(progress(stats.checked), "同步已取消");
        let name = &folder.name;
        active.insert(name.as_str());
        let selected = server
            .select(name, true)
            .with_context(|| format!("无法读取文件夹「{}」", folder.title))?;
        let epoch = selected.validity;
        let old_seq: Option<String> = db
            .conn
            .query_row(
                "SELECT modseq FROM imap_boxes WHERE source=? AND name=? AND epoch=?",
                params![source, name, epoch],
                |r| r.get(0),
            )
            .optional()?;
        let old_seq = old_seq.and_then(|v| v.parse().ok()).unwrap_or(0);
        let mut known = BTreeMap::new();
        let mut ids = BTreeMap::new();
        let mut changed_role = Vec::new();
        {
            let mut st = db.conn.prepare(
                "SELECT epoch,rid,mail,state,role FROM imap_items WHERE source=? AND folder=?",
            )?;
            let mut rows = st.query(params![source, name])?;
            while let Some(row) = rows.next()? {
                let (old, uid) = (row.get::<_, u32>(0)?, row.get::<_, u32>(1)?);
                if old != epoch {
                    missing.push((name.clone(), old, uid));
                    continue;
                }
                known.insert(uid, row.get::<_, u8>(3)?);
                ids.insert(uid, row.get::<_, i64>(2)?);
                if row.get_ref(4)?.as_str()? != folder.role {
                    changed_role.push((uid, row.get::<_, String>(4)?));
                }
            }
        }
        let metas = server
            .metadata(&selected, old_seq, &known)
            .with_context(|| format!("文件夹「{}」", folder.title))?;
        for &uid in known.keys() {
            if metas.get(&uid).is_none_or(|m| m.deleted) {
                missing.push((name.clone(), epoch, uid))
            }
        }
        db.transaction(|db|{
            if folder.custom(){
                let label=format!("服务器/{}",folder.title);
                db.conn.execute("INSERT INTO label_defs(uid,name) VALUES(?,?) ON CONFLICT(uid) DO UPDATE SET name=excluded.name WHERE name!=excluded.name",params![folder.role,label])?;
            }
            for (uid, previous) in changed_role {
                db.conn.execute("UPDATE imap_items SET role=? WHERE source=? AND folder=? AND epoch=? AND rid=?",params![folder.role,source,name,epoch,uid])?;
                reflect(db,ids[&uid],Some(known[&uid]),Some(&folder.role),Some(&previous))?;
                stats.checked+=1;
            }
            for (&uid,meta) in &metas{
                if !meta.deleted && let Some(&before)=known.get(&uid) && before!=meta.state(){
                    let n=db.conn.execute("UPDATE imap_items SET state=? WHERE source=? AND folder=? AND epoch=? AND rid=? AND state=?",params![meta.state(),source,name,epoch,uid,before])?;
                    if n>0{reflect(db,ids[&uid],Some(meta.state()),None,None)?;stats.checked+=1;}
                }
            }
            Ok(())
        })?;
        let bucket = Bucket {
            source: &source,
            folder,
            epoch,
            address: &client.account,
            rules,
        };
        let mut pending = metas
            .values()
            .rev()
            .filter(|m| !m.deleted && !known.contains_key(&m.uid));
        loop {
            let mut batch = Vec::new();
            let mut bytes = 0;
            for entry in pending.by_ref() {
                if entry.bytes > mime::MAIL_LIMIT {
                    stats.skipped += 1;
                    continue;
                }
                batch.push(entry.uid);
                bytes += entry.bytes;
                if bytes >= 4 << 20 || batch.len() >= 32 {
                    break;
                }
            }
            if batch.is_empty() {
                break;
            }
            server.bodies(&batch, |meta, raw| {
                ensure!(progress(stats.checked), "同步已取消");
                if bucket.ingest(db, meta, raw)? {
                    stats.added += 1;
                }
                stats.checked += 1;
                Ok(())
            })?;
            if rules {
                apply_rules(db, true)?;
            }
        }
        complete.push((folder, epoch, selected.modseq));
    }
    ensure!(progress(stats.checked), "同步已取消");
    // Missing entries are retired only after every LIST, SELECT, UID and
    // literal response completed, never from a partially observed mailbox.
    {
        let mut st = db
            .conn
            .prepare("SELECT folder,epoch,rid FROM imap_items WHERE source=?")?;
        let mut rows = st.query([&source])?;
        while let Some(row) = rows.next()? {
            let folder: String = row.get(0)?;
            if !active.contains(folder.as_str()) {
                missing.push((folder, row.get(1)?, row.get(2)?))
            }
        }
    }
    db.transaction(|db|{
        ensure!(db.settings()?.mail.as_ref()==Some(&client.cfg),"邮箱配置已变更，停止旧服务器同步");
        reconcile_removed(db,&source,&missing)?;
        db.set(&format!("imap-move:{source}"),if server.can_move(){"yes"}else{"no"})?;
        db.conn.execute("DELETE FROM kv WHERE key LIKE 'imap-refresh:%' AND value=?",[&source])?;
        db.conn.execute("DELETE FROM imap_boxes WHERE source=?",[&source])?;
        for (folder,epoch,modseq) in complete{
            db.conn.execute("INSERT INTO imap_boxes(source,name,role,epoch,modseq) VALUES(?,?,?,?,?)",params![source,folder.name,folder.role,epoch,modseq.to_string()])?;
        }
        db.conn.execute("DELETE FROM label_defs WHERE uid LIKE 'imap-folder:%' AND NOT EXISTS(SELECT 1 FROM imap_boxes WHERE role=label_defs.uid)",[])?;
        Ok(())
    })?;
    stats.checked += missing.len();
    server.quit();
    Ok(())
}
pub(super) fn run(
    db: &Store,
    client: &Client,
    mut progress: impl FnMut(usize) -> bool,
) -> Result<Stats> {
    let key = format!("synced:{}", client.cfg.source());
    let mut stats = Stats {
        full: db.get(&key)?.is_none(),
        ..Stats::default()
    };
    let current = db.settings()?;
    ensure!(
        current.account == client.account && current.mail.as_ref() == Some(&client.cfg),
        "同步账号或服务器不匹配"
    );
    let imap = client.cfg.receive == Receive::Imap;
    apply_rules(db, imap)?;
    if imap {
        imap_sync(db, client, &mut stats, &mut progress)?;
    } else {
        pop_sync(db, client, &mut stats, &mut progress)?;
    }
    apply_rules(db, imap)?;
    db.set(&key, &now().to_string())?;
    Ok(stats)
}
pub fn sync(db: &Store, settings: &Settings, progress: impl FnMut(usize) -> bool) -> Result<Stats> {
    let cfg = settings.mail.as_ref().context("未配置普通邮箱")?;
    let client = credentials::load(&settings.account, cfg)?;
    run(db, &client, progress)
}
