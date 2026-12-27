//! Ordinary mail reuses the durable local outbox. No protocol response body
//! or authentication secret is recorded in task status.
use super::{Client, Receive, credentials, imap::Imap, smtp, wire};
use crate::{mime, model::*, outbox::Outgoing, store::Store};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::{OptionalExtension, params};

struct Job {
    id: i64,
    kind: String,
    uid: String,
    data: String,
    attempts: i32,
}
fn claim(db: &Store, allow_imap: bool) -> Result<Option<Job>> {
    Ok(db
        .conn
        .query_row(
            "UPDATE work SET status='running',attempts=attempts+1 WHERE id=(
           SELECT w.id FROM work w WHERE w.status IN ('pending','offline') AND w.due<=?
           AND (w.kind='send' OR (? AND w.kind IN ('labels','append')
               AND NOT EXISTS(SELECT 1 FROM kv WHERE key='imap-refresh:'||w.uid) AND NOT EXISTS(
               SELECT 1 FROM work old WHERE old.kind=w.kind AND old.uid=w.uid AND old.id<w.id)))
           ORDER BY w.kind='send' DESC,w.id LIMIT 1)
         RETURNING id,kind,uid,data,attempts",
            params![now(), allow_imap],
            |r| {
                Ok(Job {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    uid: r.get(2)?,
                    data: r.get(3)?,
                    attempts: r.get(4)?,
                })
            },
        )
        .optional()?)
}

fn pending_failure(
    db: &Store,
    job: &Job,
    e: anyhow::Error,
    uncertain: bool,
) -> Result<Option<String>> {
    let offline = !uncertain && wire::is_offline(&e);
    let retry = e.is::<smtp::Temporary>() || job.kind == "labels";
    let status = if uncertain {
        "verify"
    } else if offline {
        "offline"
    } else if retry && job.attempts < 8 {
        "pending"
    } else {
        "failed"
    };
    let reason = if uncertain {
        "SMTP 提交后未收到明确回执，请先核实已发送邮件".to_owned()
    } else if offline {
        "邮件服务器暂不可达，恢复连接后自动重试".to_owned()
    } else {
        compact(&e.to_string(), 140)
    };
    let mut wait = 5 * (1i64 << job.attempts.clamp(0, 7));
    if offline {
        wait = wait.min(60)
    }
    db.conn.execute("UPDATE work SET status=?1,error=?2,due=?3,attempts=CASE WHEN ?1='offline' THEN MIN(attempts,3) ELSE attempts END WHERE id=?4 AND status='running'",
        params![status,reason,now()+wait,job.id])?;
    bail!("{reason}")
}

fn record_sent(db: &Store, job: &Job, append: bool) -> Result<()> {
    let item: Outgoing = serde_json::from_str(&job.data)?;
    let raw = URL_SAFE_NO_PAD.decode(&item.raw)?;
    let mut message = mime::parse(&raw)?;
    ensure!(message.rfc_id == job.uid, "投递快照编号不匹配");
    message.uid = format!("smtp:{}", job.uid);
    message.labels = vec!["SENT".into()];
    message.ts = now();
    if !item.draft.thread.is_empty() {
        message.thread.clone_from(&item.draft.thread)
    }
    db.transaction(|db|{
        ensure!(db.conn.execute("DELETE FROM work WHERE id=? AND status='delivered'",[job.id])?==1,"邮件已被处理");
        let existing=db.conn.query_row("SELECT id FROM mail WHERE rfc_id=? AND (flags & ?)!=0 AND (uid LIKE 'smtp:%' OR uid LIKE 'imap:%') ORDER BY uid LIKE 'smtp:%' DESC LIMIT 1",
            params![job.uid,bits::SENT],|r|r.get::<_,i64>(0)).optional()?;
        if let Some(id)=existing {
            // IMAP may have filed a sent copy while SMTP was awaiting its final
            // response. Merge private envelope metadata only in our own cache.
            if !message.bcc.is_empty() {
                let mut saved=db.message(id)?;
                if saved.bcc.is_empty() && email(&saved.from).eq_ignore_ascii_case(email(&message.from)) {
                    saved.bcc.clone_from(&message.bcc);
                    if let Some(header)=message.headers.get("bcc") {
                        saved.headers.insert("bcc".into(),header.clone());
                    }
                    for (slot,part) in saved.parts.iter_mut().enumerate(){
                        part.data=db.attachment(id,slot)?;
                    }
                    db.upsert(&saved)?;
                }
            }
        }else{
            db.upsert(&message)?;
            if append{
                db.enqueue("append",&job.uid,now(),&item.raw)?;
            }
        }
        for field in [&message.to,&message.cc,&message.bcc]{
            for addr in mime::addresses(field).unwrap_or_default(){
                db.conn.execute("UPDATE contacts SET uses=uses+1 WHERE address=?",[addr.to_lowercase()])?;
            }
        }
        Ok(())
    })?;
    crate::draft_files::release(db, &item.draft);
    Ok(())
}
fn filed(server: &mut Imap, uid: &str) -> Result<(Option<String>, bool)> {
    let Some(folder) = server.folders()?.into_iter().find(|f| f.role == "SENT") else {
        return Ok((None, false));
    };
    let selected = server.select(&folder.name, true)?;
    let found = selected.count > 0 && !server.find(uid)?.is_empty();
    Ok((Some(folder.name), found))
}
fn sent_copy(server: &mut Imap, job: &Job) -> Result<()> {
    let (folder, already) = filed(server, &job.uid)?;
    let folder = folder.context("未找到 IMAP 已发送文件夹，邮件已投递并保留在本机")?;
    if !already {
        let raw = URL_SAFE_NO_PAD.decode(&job.data)?;
        server.append(&folder, &smtp::transport_copy(&raw)?)?;
    }
    Ok(())
}
fn flag(delta: &Delta, name: &str) -> Option<bool> {
    if delta.add.iter().any(|v| v == name) {
        Some(true)
    } else if delta.remove.iter().any(|v| v == name) {
        Some(false)
    } else {
        None
    }
}
fn modify(
    db: &Store,
    server: &mut Imap,
    client: &Client,
    job: &Job,
    needs_refresh: &mut bool,
) -> Result<bool> {
    let d: Delta = serde_json::from_str(&job.data)?;
    let source = client.cfg.source();
    let custom = d
        .add
        .iter()
        .find(|tag| tag.starts_with("imap-folder:"))
        .map(String::as_str);
    let dest = if custom.is_some() {
        custom
    } else if flag(&d, "TRASH") == Some(true) {
        Some("TRASH")
    } else if flag(&d, "SPAM") == Some(true) {
        Some("SPAM")
    } else if flag(&d, "INBOX") == Some(true) {
        Some("INBOX")
    } else if flag(&d, "INBOX") == Some(false) {
        Some("ARCHIVE")
    } else {
        None
    };
    let (seen, star) = (flag(&d, "UNREAD").map(|v| !v), flag(&d, "STARRED"));
    let targets = db
        .conn
        .prepare(
            "SELECT i.folder,i.epoch,i.rid,i.role FROM imap_items i JOIN mail m ON i.mail=m.id
        WHERE i.source=? AND m.uid=? ORDER BY i.role='INBOX' DESC,i.folder",
        )?
        .query_map(params![source, job.uid], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, u32>(1)?,
                r.get::<_, u32>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if targets.is_empty() {
        return Ok(false);
    }
    let destination = if let Some(role) = dest {
        db.conn
            .query_row(
                "SELECT name FROM imap_boxes WHERE source=? AND role=? ORDER BY name LIMIT 1",
                params![source, role],
                |r| r.get::<_, String>(0),
            )
            .optional()?
    } else {
        None
    };
    let mut moved = dest.is_none()
        || targets
            .iter()
            .any(|(_, _, _, role)| Some(role.as_str()) == dest);
    let mut applied = seen.is_none() && star.is_none();
    let source_exists = targets.iter().any(|v| d.remove.first() == Some(&v.3));
    for (folder, epoch, uid, role) in targets {
        // Do not move virtual aggregate folders or archive non-inbox copies.
        let move_this = !moved
            && (custom.is_none() || d.remove.first() == Some(&role) || !source_exists)
            && server.can_move()
            && destination.is_some()
            && !matches!(role.as_str(), "STARRED" | "ALL" | "IMPORTANT" | "DRAFT")
            && (dest != Some("ARCHIVE") || role == "INBOX");
        if !move_this && seen.is_none() && star.is_none() {
            continue;
        }
        let mailbox = server.select(&folder, false)?;
        ensure!(
            mailbox.validity == epoch,
            "IMAP 邮件编号已重建，等待同步后核对"
        );
        if !mailbox.writable {
            continue;
        }
        if seen.is_some() || star.is_some() {
            server.flags(uid, seen, star)?;
            applied = true;
        }
        if move_this && let Some(target) = &destination {
            // MOVE invalidates the source UID. Keep any subsequent edits queued
            // until COPYUID proves the new mapping or a full snapshot reconciles it.
            let key = format!("imap-refresh:{}", job.uid);
            db.set(&key, &source)?;
            *needs_refresh = true;
            let assigned = server.move_mail(uid, target)?;
            if let Some((new_epoch, new_uid)) = assigned
                && let Some(new_role) = dest
            {
                db.transaction(|db|{
                    let moved=db.conn.query_row("UPDATE OR IGNORE imap_items SET folder=?1,epoch=?2,rid=?3,role=?4
                        WHERE source=?5 AND folder=?6 AND epoch=?7 AND rid=?8
                        AND EXISTS (SELECT 1 FROM imap_boxes WHERE source=?5 AND name=?1 AND epoch=?2 AND role=?4) RETURNING mail",
                        params![target,new_epoch,new_uid,new_role,source,folder,epoch,uid],|r|r.get::<_,i64>(0)).optional()?;
                    if let Some(id)=moved {
                        super::sync::reflect(db,id,None,Some(new_role),Some(&role))?;
                        db.conn.execute("DELETE FROM kv WHERE key=?",[&key])?;
                    }
                    Ok(())
                })?;
            }
            moved = true;
        }
    }
    Ok(applied && moved)
}

/// Reuse the authenticated IMAP session across one small batch of pending changes.
#[derive(Default)]
pub struct Delivery {
    imap: Option<Imap>,
    key: String,
    pub needs_refresh: bool,
}
impl Delivery {
    pub fn process_next(
        &mut self,
        db: &Store,
        settings: &Settings,
        allow_imap: bool,
    ) -> Result<Option<String>> {
        self.process(db, settings, allow_imap, || {
            credentials::load(
                &settings.account,
                settings.mail.as_ref().context("没有配置收发服务")?,
            )
        })
    }
    pub(super) fn process(
        &mut self,
        db: &Store,
        s: &Settings,
        allow_imap: bool,
        login: impl FnOnce() -> Result<Client>,
    ) -> Result<Option<String>> {
        let cfg = s.mail.as_ref().context("未连接普通邮箱")?;
        let append = cfg.append_sent && cfg.receive == Receive::Imap;
        // An acknowledged send can only repeat local indexing, never SMTP.
        if let Some((id, uid, data)) = db
            .conn
            .query_row(
                "SELECT id,uid,data FROM work WHERE kind='send' AND status='delivered' LIMIT 1",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?
        {
            let actual = db.settings()?;
            ensure!(
                actual.account == s.account && actual.mail == s.mail,
                "账号已变化，等待原账号完成入库"
            );
            record_sent(
                db,
                &Job {
                    id,
                    uid,
                    data,
                    kind: "send".into(),
                    attempts: 0,
                },
                append,
            )?;
            return Ok(Some("send".into()));
        }
        let Some(job) = claim(db, allow_imap)? else {
            return Ok(None);
        };
        let mut uncertain = false;
        let mut remote = true;
        let work = (|| -> Result<()> {
            let actual = db.settings()?;
            ensure!(
                actual.account == s.account && actual.mail == s.mail,
                "邮箱配置已更改，请核对待发邮件"
            );
            let client = login()?;
            ensure!(
                client.account == s.account && &client.cfg == cfg,
                "邮箱投递身份不符"
            );
            if job.kind == "send" {
                let out: Outgoing = serde_json::from_str(&job.data)?;
                ensure!(
                    out.draft.gmail_id.is_empty() && out.draft.gmail_version.is_empty(),
                    "Gmail 草稿不能通过此账号发送"
                );
                let raw = URL_SAFE_NO_PAD.decode(&out.raw)?;
                let mut smtp = smtp::Smtp::login(&client.login(true))?;
                smtp.deliver(&client.account, &out.draft, &raw, &mut uncertain)?;
                smtp.quit();
            } else {
                ensure!(cfg.receive == Receive::Imap, "该操作仅适用于 IMAP");
                let key = cfg.key(&s.account)?;
                if self.key != key || self.imap.is_none() {
                    self.imap = Some(Imap::login(&client.login(false))?);
                    self.key = key;
                }
                let server = self.imap.as_mut().context("无法打开 IMAP 连接")?;
                if job.kind == "append" {
                    sent_copy(server, &job)?
                } else {
                    remote = modify(db, server, &client, &job, &mut self.needs_refresh)?;
                }
            }
            Ok(())
        })();
        if let Err(e) = work {
            self.imap = None;
            return pending_failure(db, &job, e, uncertain);
        }
        if job.kind == "send" {
            // Write a separate durable receipt before parsing or indexing anything.
            db.conn.execute(
                "UPDATE work SET status='delivered',error='' WHERE id=? AND status='running'",
                [job.id],
            )?;
            record_sent(db, &job, append)?;
        } else {
            db.conn
                .execute("DELETE FROM work WHERE id=? AND status='running'", [job.id])?;
        }
        Ok(Some(if remote {
            job.kind
        } else {
            "local-only".into()
        }))
    }
}
impl Drop for Delivery {
    fn drop(&mut self) {
        if let Some(server) = self.imap.take() {
            server.quit()
        }
    }
}
pub fn check_uncertain(db: &Store, id: i64) -> Result<bool> {
    let settings = db.settings()?;
    let cfg = settings.mail.as_ref().context("未配置普通邮箱")?;
    let (uid, data): (String, String) = db.conn.query_row(
        "SELECT uid,data FROM work WHERE id=? AND kind='send' AND status='verify'",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let local=db.conn.query_row("SELECT EXISTS(SELECT 1 FROM mail WHERE rfc_id=? AND (flags & ?)!=0 AND (uid LIKE 'imap:%' OR uid LIKE 'smtp:%'))",
        params![uid,bits::SENT],|r|r.get::<_,bool>(0))?;
    let found = if !local && cfg.receive == Receive::Imap {
        let client = credentials::load(&settings.account, cfg)?;
        let mut server = Imap::login(&client.login(false))?;
        let found = filed(&mut server, &uid)?.1;
        server.quit();
        found
    } else {
        local
    };
    if found {
        ensure!(
            db.conn.execute(
                "UPDATE work SET status='delivered' WHERE id=? AND status='verify'",
                [id]
            )? == 1,
            "投递记录已更新"
        );
        record_sent(
            db,
            &Job {
                id,
                uid,
                data,
                kind: "send".into(),
                attempts: 0,
            },
            false,
        )?;
    } else {
        db.conn.execute("UPDATE work SET status='failed',error='无法确认是否已投递，重试前请人工核对，以免重复发送' WHERE id=? AND status='verify'",[id])?;
    }
    Ok(found)
}
