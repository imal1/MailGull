//! IMAP folders are remote mailboxes, distinct from local user labels.
use super::Receive;
use crate::{model::*, store::Store};
use anyhow::{Result, ensure};
use rusqlite::params;

pub fn destinations(db: &Store, settings: &Settings) -> Result<Vec<(String, String)>> {
    let Some(cfg) = settings
        .mail
        .as_ref()
        .filter(|s| s.receive == Receive::Imap)
    else {
        return Ok(Vec::new());
    };
    let source = cfg.source();
    if db.get(&format!("imap-move:{source}"))?.as_deref() != Some("yes") {
        return Ok(Vec::new());
    }
    let mut st=db.conn.prepare_cached("SELECT DISTINCT b.role,l.name FROM imap_boxes b
        JOIN label_defs l ON l.uid=b.role WHERE source=? AND role LIKE 'imap-folder:%' ORDER BY l.name COLLATE NOCASE")?;
    Ok(st
        .query_map([&source], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// A folder move affects a single physical membership per message. Preserve
/// virtual All Mail, starred, other copies and unrelated local labels.
pub fn move_to(db: &Store, ids: &[i64], destination: &str, preferred: &str) -> Result<usize> {
    db.transaction(|db| {
        let settings = db.settings()?;
        ensure!(
            destinations(db, &settings)?
                .iter()
                .any(|(role, _)| role == destination),
            "服务器未提供这个移动目的地，请刷新邮箱"
        );
        let source = settings
            .mail
            .as_ref()
            .expect("IMAP destination checked")
            .source();
        let mut moved = 0;
        for &id in ids {
            let msg = db.summary(id, 1)?;
            if msg.has(bits::DRAFT) || msg.labels.iter().any(|s| s == destination) {
                continue;
            }
            let mut st = db.conn.prepare_cached(
                "SELECT DISTINCT role FROM imap_items WHERE source=?1 AND mail=?2
                 AND role NOT IN ('ALL','IMPORTANT','STARRED','DRAFT')
                 ORDER BY role=?3 DESC,role='INBOX' DESC,role='SENT',role",
            )?;
            let roles = st
                .query_map(params![source, id, preferred], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let Some(role) = roles.first() else {
                continue;
            };
            let uid: String = db
                .conn
                .query_row("SELECT uid FROM mail WHERE id=?", [id], |r| r.get(0))?;
            let mut d = Delta::new(&[destination], &[role, "SNOOZED"]);
            d.snooze = Some(0);
            db.modify(&[id], &d, false)?;
            db.enqueue("labels", &uid, now(), &serde_json::to_string(&d)?)?;
            moved += 1;
        }
        ensure!(moved > 0, "没有可移动的服务器邮件，可能已在目标文件夹");
        Ok(moved)
    })
}

/// Explicit cancellation of an undeliverable change never touches a send job.
pub fn keep_local(db: &Store, id: i64) -> Result<()> {
    db.transaction(|db| {
        ensure!(db.settings()?.mail.is_some(), "只能保留本机的普通邮箱操作");
        ensure!(
            db.conn.execute(
                "DELETE FROM work WHERE id=? AND kind IN ('labels','append')
            AND status IN ('pending','offline','failed') AND (error!='' OR status='failed')",
                [id]
            )? == 1,
            "这项同步任务已经处理或正在执行"
        );
        Ok(())
    })
}
