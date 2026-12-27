//! Snapshots of explicitly attached files are private to one draft and account.
//! Sending and previewing use the same bytes even if the source file changes.
use crate::{
    mime::safe_name,
    model::Draft,
    native,
    store::{Store, private_dir},
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

pub const LIMIT: u64 = 25 * 1024 * 1024;
const FOLDER: &str = "draft-files";
fn root(db: &Store, id: &str) -> Result<PathBuf> {
    ensure!(
        id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "草稿编号无效"
    );
    let dir = db
        .conn
        .path()
        .and_then(|p| Path::new(p).parent())
        .context("未设置草稿附件目录")?;
    Ok(dir.join(FOLDER).join(id))
}
fn is_dir(dir: &Path) -> bool {
    fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
}
fn ensure_private(dir: &Path) -> Result<()> {
    private_dir(dir)?;
    ensure!(is_dir(dir), "附件目录无法使用");
    Ok(())
}
fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

/// Only managed copies are checked. A forwarded part is already stored under
/// the account's received-message directory.
pub fn check(id: &str, path: &Path, data: &[u8]) -> Result<()> {
    if path
        .ancestors()
        .nth(3)
        .and_then(Path::file_name)
        .is_some_and(|s| s == FOLDER)
        && path
            .ancestors()
            .nth(2)
            .and_then(Path::file_name)
            .is_some_and(|s| s == id)
    {
        ensure!(
            path.parent()
                .and_then(Path::file_name)
                .is_some_and(|s| s == digest(data).as_str()),
            "本机附件副本已改变，请移除后重新添加"
        );
    }
    Ok(())
}

pub fn stage(db: &Store, draft: &Draft, sources: &[PathBuf]) -> Result<Vec<PathBuf>> {
    if sources.is_empty() {
        return Ok(vec![]);
    }
    let dir = root(db, &draft.id)?;
    ensure_private(dir.parent().unwrap())?;
    ensure_private(&dir)?;
    let mut total = draft.files.iter().try_fold(0u64, |n, p| {
        fs::metadata(p).map(|m| n.saturating_add(m.len()))
    })?;
    let mut pending = Vec::new();
    for source in sources {
        if draft.files.contains(source) {
            continue;
        }
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(source)
            .context("附件无法读取，请选择原始文件")?;
        let meta = file.metadata()?;
        ensure!(meta.is_file(), "只能添加文件作为附件");
        ensure!(meta.len() <= LIMIT, "附件超过 25 MB，请减小文件后重试");
        let mut content = Vec::with_capacity(meta.len() as usize);
        file.take(meta.len() + 1).read_to_end(&mut content)?;
        ensure!(
            content.len() as u64 == meta.len(),
            "附件正在修改，请稍后重试"
        );
        let name = safe_name(&source.file_name().context("文件名无效")?.to_string_lossy());
        ensure!(Path::new(&name).file_name().is_some(), "附件名无效");
        let dest = dir.join(digest(&content)).join(name);
        if draft.files.contains(&dest) || pending.iter().any(|(p, _)| p == &dest) {
            continue;
        }
        total = total.saturating_add(meta.len());
        ensure!(total <= LIMIT, "附件合计超过 25 MB，请减小文件后重试");
        pending.push((dest, content));
    }
    let mut added = Vec::new();
    for (path, content) in pending {
        if let Err(e) = ensure_private(path.parent().unwrap())
            .and_then(|_| native::write_attachment(&path, &content))
        {
            for p in &added {
                release_one(db, &draft.id, PathBuf::as_path(p));
            }
            return Err(e);
        }
        added.push(path);
    }
    Ok(added)
}

/// Never unlink a user's original file, a forwarded message part, or a copy
/// belonging to another account. Directory removal is non-recursive.
pub fn release_one(db: &Store, id: &str, path: &Path) {
    let (Ok(base), Some(hash)) = (root(db, id), path.parent()) else {
        return;
    };
    if hash.parent() != Some(base.as_path())
        || !is_dir(base.parent().unwrap())
        || !is_dir(&base)
        || !is_dir(hash)
        || !hash
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return;
    }
    if fs::remove_file(path).is_ok() {
        let _ = fs::remove_dir(hash);
        let _ = fs::remove_dir(base);
    }
}
pub fn release(db: &Store, draft: &Draft) {
    for path in &draft.files {
        release_one(db, &draft.id, path)
    }
}
