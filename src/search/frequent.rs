//! A bounded, optional accelerator for broad searches in a newly opened mailbox.
//! A sample chooses candidate terms only. FTS5 computes their exact membership
//! on one snapshot. Ranking and per-thread visibility always use the live rows.
use super::{Index, Mask, Store};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

const MAX_TERMS: usize = 512;
const BUDGET: usize = 12 << 20;

// Repeated subjects can have longer, useful phrases, for instance a vendor
// name followed by a monthly statement. Cap the work even for very long MIME.
fn candidates(db: &Store) -> rusqlite::Result<Vec<(String, bool)>> {
    let mut stmt = db.conn.prepare(
        "SELECT substr(subject,1,320),substr(body,1,2200) FROM search ORDER BY rowid DESC LIMIT 256"
    )?;
    let mut rows = stmt.query([])?;
    let mut counts = HashMap::<(String, bool), usize>::new();
    while let Some(row) = rows.next()? {
        let mut seen = HashSet::new();
        for column in 0..2 {
            let raw = row.get_ref(column)?.as_str().unwrap_or_default();
            let words: Vec<_> = raw
                .split(|ch: char| !ch.is_alphanumeric())
                .filter(|s| !s.is_empty())
                .take(160)
                .map(str::to_ascii_lowercase)
                .collect();
            for width in 1..=if column == 0 { 8 } else { 2 } {
                for window in words.windows(width).take(if width > 2 { 24 } else { 160 }) {
                    if window.iter().map(String::len).sum::<usize>() <= 96 {
                        seen.insert(window.join(" "));
                    }
                }
            }
            if column == 0 {
                for phrase in &seen {
                    *counts.entry((phrase.clone(), true)).or_default() += 1;
                }
            }
        }
        for phrase in seen {
            *counts.entry((phrase, false)).or_default() += 1;
        }
    }
    let mut popular: Vec<_> = counts.into_iter().filter(|(_, n)| *n >= 16).collect();
    popular.sort_unstable_by(|(a, n), (b, m)| m.cmp(n).then_with(|| a.cmp(b)));
    Ok(popular.into_iter().map(|v| v.0).take(MAX_TERMS).collect())
}

fn term_key(term: &str, subject: bool) -> [u8; 32] {
    Sha256::new()
        .chain_update([u8::from(subject)])
        .chain_update(term.as_bytes())
        .finalize()
        .into()
}

fn checksum(key: &[u8], bits: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(key)
        .chain_update(bits)
        .finalize()
        .into()
}

// A deferred transaction does not prevent the UI from writing while
// memberships are being computed. A concurrent edit causes SQLITE_BUSY on
// upgrade, which the optional maintenance path already handles.
pub(crate) fn prepare(db: &Store) -> rusqlite::Result<()> {
    let tx = db.conn.unchecked_transaction()?;
    let (count, high): (usize, usize) =
        tx.query_row("SELECT count(*),coalesce(max(id),0) FROM mail", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let width = (high / 64 + 1) * 8;
    if count < 4096 || width > BUDGET / 8 {
        return Ok(());
    }
    let mut entries = Vec::new();
    {
        let mut query = tx.prepare("SELECT rowid FROM search WHERE search MATCH ?")?;
        let mut titles =
            tx.prepare("SELECT rowid FROM subject_search WHERE subject_search MATCH ?")?;
        for (term, subject) in candidates(db)?.into_iter().take(BUDGET / width) {
            let mut bits = vec![0u8; width];
            let statement = if subject { &mut titles } else { &mut query };
            let mut hits = statement.query([format!("\"{term}\"")])?;
            let mut n = 0;
            while let Some(hit) = hits.next()? {
                let id = hit.get::<_, usize>(0)?;
                if id > high {
                    return Err(rusqlite::Error::InvalidQuery);
                }
                bits[id / 8] |= 1 << (id % 8);
                n += 1;
            }
            if n >= count / 16 {
                let key = term_key(&term, subject);
                entries.push((key, bits));
            }
        }
    }
    tx.execute("DELETE FROM frequent_terms", [])?;
    for (key, bits) in entries {
        tx.prepare_cached("INSERT INTO frequent_terms(term,hits,checksum) VALUES(?,?,?)")?
            .execute(params![key, bits, checksum(&key, &bits)])?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO kv VALUES('frequent_through',?)",
        [high.to_string()],
    )?;
    tx.commit()
}

pub(crate) fn verify(db: &Store) -> anyhow::Result<()> {
    let mut stmt = db
        .conn
        .prepare("SELECT term,hits,checksum FROM frequent_terms")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let key = row.get_ref(0)?.as_blob()?;
        let bits = row.get_ref(1)?.as_blob()?;
        anyhow::ensure!(
            checksum(key, bits) == row.get_ref(2)?.as_blob()?,
            "高频词索引需要重建"
        );
    }
    Ok(())
}

pub(super) fn lookup(
    index: &Index,
    db: &Store,
    query: &str,
    subject: bool,
) -> anyhow::Result<Option<Mask>> {
    let Some(raw) = query.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return Ok(None);
    };
    if raw.len() > 320 || raw.contains('"') {
        return Ok(None);
    }
    let term = raw
        .split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    let key = term_key(&term, subject);
    let mut stmt = db.conn.prepare_cached(
        "SELECT CAST(k.value AS INTEGER), f.hits, f.checksum FROM frequent_terms f
         JOIN kv k ON k.key='frequent_through' WHERE f.term=?",
    )?;
    let found = stmt
        .query_row([key], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, Vec<u8>>(2)?,
            ))
        })
        .optional()?;
    let Some((limit, bits, expected)) = found else {
        return Ok(None);
    };
    if limit <= 0
        || limit as usize >= bits.len() * 8
        || checksum(&key, &bits).as_slice() != expected
    {
        return Ok(None);
    }
    let mut mask = Mask::empty(index.rows.len());
    let limit = limit as usize;
    let words = limit / 64 + 1;
    for (slot, bytes) in mask.0.iter_mut().zip(bits.as_chunks::<8>().0).take(words) {
        *slot = u64::from_le_bytes(*bytes);
    }
    if let Some(last) = mask.0.get_mut(words - 1) {
        *last &= u64::MAX >> (63 - limit % 64);
    }
    // Existing message IDs are never reused after deletion. Visibility
    // masks exclude removed rows. New or replaced content at/after the
    // first changed ID is matched directly against the current FTS index.
    if limit + 1 < index.rows.len() {
        let recent = index.via_sql(
            db,
            if subject {
                "SELECT rowid FROM subject_search WHERE subject_search MATCH ?1 AND rowid>?2"
            } else {
                "SELECT rowid FROM search WHERE search MATCH ?1 AND rowid>?2"
            },
            params![query, limit],
        )?;
        mask.merge(&recent, true);
    }
    Ok(Some(mask))
}
