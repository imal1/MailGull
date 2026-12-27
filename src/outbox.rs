use crate::{
    gmail::{self, Api},
    mime,
    model::*,
    store::Store,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct Outgoing {
    pub draft: Draft,
    pub raw: String,
}
#[derive(Debug, Clone)]
pub struct Pending {
    pub id: i64,
    pub due: i64,
    pub status: String,
    pub error: String,
    pub subject: String,
    pub to: String,
}
pub fn schedule(db: &Store, draft: &Draft, account: &str, due: i64) -> Result<i64> {
    let mid = format!("{}@mailgull.local", unique());
    let bytes = mime::build(draft, account, &mid)?;
    let data = serde_json::to_string(&Outgoing {
        draft: draft.clone(),
        raw: URL_SAFE_NO_PAD.encode(bytes),
    })?;
    db.transaction(|db| {
        let id = db.enqueue("send", &mid, due, &data)?;
        db.discard_draft(&draft.id)?;
        Ok(id)
    })
}
pub fn save_vacation(db: &Store, value: Vacation) -> Result<Settings> {
    let start = value
        .start_time
        .as_deref()
        .map(str::parse::<i64>)
        .transpose()?;
    let end = value
        .end_time
        .as_deref()
        .map(str::parse::<i64>)
        .transpose()?;
    if value.enable_auto_reply {
        ensure!(!value.body().trim().is_empty(), "请填写自动回复正文");
        ensure!(
            end.is_none_or(|t| t > now() * 1000 && start.is_none_or(|v| t > v)),
            "请检查开始、结束时间"
        );
    }
    db.transaction(|db| {
        let data = serde_json::to_string(&value)?;
        db.conn.execute(
            "DELETE FROM work WHERE kind='vacation' AND status!='running'",
            [],
        )?;
        let settings = db.edit_settings(|s| s.vacation = value)?;
        db.enqueue("vacation", &settings.account, now(), &data)?;
        Ok(settings)
    })
}
pub fn list(db: &Store) -> Result<Vec<Pending>> {
    Ok(db.conn.prepare("SELECT id,due,status,error,json_extract(data,'$.draft.subject'),json_extract(data,'$.draft.to') FROM work WHERE kind='send' ORDER BY due")?
        .query_map([],|r|Ok(Pending{id:r.get(0)?,due:r.get(1)?,status:r.get(2)?,error:r.get(3)?,subject:r.get(4)?,to:r.get(5)?}))?.collect::<rusqlite::Result<_>>()?)
}
pub fn sync_issues(db: &Store) -> Result<Vec<Pending>> {
    let mut stmt=db.conn.prepare_cached("SELECT w.id,w.due,w.status,w.error,w.kind,m.subject FROM work w
            LEFT JOIN mail m ON m.uid=w.uid WHERE w.kind!='send' AND (w.status='failed' OR w.error!='') ORDER BY w.id LIMIT 100")?;
    let rows = stmt.query_map([], |row| {
        let kind = row.get::<_, String>(4)?;
        Ok(Pending {
            id: row.get(0)?,
            due: row.get(1)?,
            status: row.get(2)?,
            error: row.get(3)?,
            subject: if kind == "append" {
                "已发送副本".into()
            } else if kind == "vacation" {
                "自动回复".into()
            } else {
                "标签变更".into()
            },
            to: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
pub fn cancel(db: &Store, id: i64) -> Result<Draft> {
    db.transaction(|db|{
        let data:String=db.conn.query_row("DELETE FROM work WHERE id=? AND kind='send' AND status IN ('pending','failed','offline') RETURNING data",[id],|r|r.get(0)).optional()?.context("已发送、正在发送或结果待核实，无法撤销")?;
        let item:Outgoing=serde_json::from_str(&data)?;
        db.save_draft(&item.draft)?;
        Ok(item.draft)
    })
}
pub fn reset_interrupted(db: &Store) -> Result<()> {
    db.conn.execute("UPDATE work SET status='verify',error='上次投递被中断，等待核实' WHERE kind='send' AND status='running'",[])?;
    db.conn.execute(
        "UPDATE work SET status='pending' WHERE kind!='send' AND status='running'",
        [],
    )?;
    resume_offline(db)
}
pub fn resume_offline(db: &Store) -> Result<()> {
    // Offline rows have already reached their delivery deadline. Never
    // advance a scheduled message or an unconfirmed delivery.
    db.conn
        .execute("UPDATE work SET due=? WHERE status='offline'", [now()])?;
    Ok(())
}
pub fn retry(db: &Store, id: i64) -> Result<()> {
    ensure!(db.conn.execute("UPDATE work SET status='pending',due=?,error='',attempts=0 WHERE id=? AND status='failed'",params![now(),id])?==1,"当前邮件尚未确认发送状态");
    Ok(())
}
pub fn check_uncertain(db: &Store, api: &mut impl Api, id: i64) -> Result<bool> {
    let (uid, draft): (String,String) = db.conn.query_row(
        "SELECT uid, json_extract(data,'$.draft') FROM work WHERE id=? AND kind='send' AND status='verify'",
        [id],
        |r| Ok((r.get(0)?,r.get(1)?)),
    )?;
    if gmail::was_sent(api, &uid)? {
        db.conn
            .execute("DELETE FROM work WHERE id=? AND status='verify'", [id])?;
        if let Ok(d) = serde_json::from_str(&draft) {
            crate::draft_files::release(db, &d);
        }
        return Ok(true);
    }
    db.conn.execute("UPDATE work SET status='failed',error='已发送中未找到此邮件，重新投递前请人工核对' WHERE id=? AND status='verify'",[id])?;
    Ok(false)
}
pub fn local_send(db: &Store, id: i64) -> Result<()> {
    let draft=db.transaction(|db|{
        let data:String=db.conn.query_row("DELETE FROM work WHERE id=? AND kind='send' AND status='pending' AND due<=? RETURNING data",params![id,now()],|r|r.get(0))?;
        let out:Outgoing=serde_json::from_str(&data)?;
        let mut m=mime::parse(&URL_SAFE_NO_PAD.decode(&out.raw)?)?;
        m.labels=vec!["SENT".into()];m.ts=now();
        if !out.draft.thread.is_empty(){m.thread.clone_from(&out.draft.thread);}
        db.upsert(&m)?;Ok(out.draft)
    })?;
    crate::draft_files::release(db, &draft);
    Ok(())
}
pub fn process_next(db: &Store, api: &mut impl Api) -> Result<Option<String>> {
    let ts = now();
    // Only one writer wins the transition. A failed change to a given
    // message must not be overtaken by a later change for that message.
    let job = db
        .conn
        .query_row(
            "UPDATE work SET status='running',attempts=attempts+1 WHERE id=(SELECT w.id FROM work w
          WHERE w.status IN ('pending','offline') AND w.due<=? AND (w.kind='send' OR NOT EXISTS
            (SELECT 1 FROM work old WHERE old.kind=w.kind AND old.uid=w.uid AND old.id<w.id))
          ORDER BY w.kind='send' DESC,w.id LIMIT 1)
          RETURNING id,kind,uid,data,attempts",
            [ts],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i32>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((id, kind, uid, raw, attempts)) = job else {
        return Ok(None);
    };
    let mut uncertain = false;
    let mut retryable = kind != "send";
    let mut delivered = None;
    let result = (|| -> Result<()> {
        match kind.as_str() {
            "labels" => gmail::modify(api, &uid, &serde_json::from_str(&raw)?)?,
            "send" => {
                let out: Outgoing = serde_json::from_str(&raw)?;
                retryable = true;
                api.prepare_send()?;
                retryable = false;
                let link = gmail::current_draft(api, &out.draft)?;
                uncertain = true;
                let reply = if let Some(id) = link {
                    gmail::send_draft(api, &id, &out.draft.thread, &out.raw)?
                } else {
                    gmail::send(api, &out.draft.thread, &out.raw)?
                };
                uncertain =
                    reply.code >= 500 || reply.code == 408 || (200..300).contains(&reply.code);
                retryable = reply.code == 429;
                let metadata = reply.require()?;
                ensure!(
                    metadata["id"].as_str().is_some_and(|id| !id.is_empty()),
                    "缺少投递回执"
                );
                delivered = Some((out, metadata));
            }
            "vacation" => gmail::vacation(api, &serde_json::from_str(&raw)?)?,
            _ => bail!("未知的离线任务"),
        }
        Ok(())
    })();
    if let Err(e) = result {
        let offline = e
            .downcast_ref::<crate::native::TransportFailure>()
            .is_some_and(|e| e.offline());
        let status = if offline {
            "offline"
        } else if uncertain {
            "verify"
        } else if retryable && attempts < 8 {
            "pending"
        } else {
            "failed"
        };
        let reason = if offline {
            "离线，连接恢复后自动重试".into()
        } else if uncertain {
            "投递结果未知，需核实已发送邮件".into()
        } else {
            compact(&e.to_string(), 120)
        };
        let backoff = 5 * (1i64 << attempts.clamp(0, 7));
        let delay = if offline { backoff.min(60) } else { backoff };
        db.conn.execute(
            "UPDATE work SET status=?1,error=?2,due=?3,attempts=CASE WHEN ?1='offline' THEN MIN(attempts,3) ELSE attempts END WHERE id=?4",
            params![status, reason, ts + delay, id],
        )?;
        bail!("{reason}")
    }
    // Commit the delivery receipt before indexing. A disk error must never
    // put an accepted send back into the retry queue.
    db.conn.execute("DELETE FROM work WHERE id=?", [id])?;
    if let Some((out, _)) = &delivered {
        crate::draft_files::release(db, &out.draft);
    }
    if let Some((out, metadata)) = delivered
        && let Some(sent_id) = metadata["id"].as_str()
    {
        let mut sent = mime::parse(&URL_SAFE_NO_PAD.decode(&out.raw)?)?;
        sent.uid = sent_id.into();
        sent.thread = metadata["threadId"]
            .as_str()
            .unwrap_or_else(|| {
                if out.draft.thread.is_empty() {
                    sent_id
                } else {
                    &out.draft.thread
                }
            })
            .into();
        sent.labels = vec!["SENT".into()];
        sent.ts = now();
        db.transaction(|db| {
            if !out.draft.gmail_version.is_empty() {
                db.remove(&out.draft.gmail_version)?;
            }
            db.upsert(&sent)?;
            for dest in [&sent.to, &sent.cc, &sent.bcc] {
                for addr in mime::addresses(dest).unwrap_or_default() {
                    db.conn.execute(
                        "UPDATE contacts SET uses=uses+1 WHERE address=?",
                        [addr.to_lowercase()],
                    )?;
                }
            }
            Ok(())
        })?;
    }
    Ok(Some(kind))
}
