//! Worker ownership and account isolation. No shared DB connections between
//! GPUI, FTS scans or Google HTTP work.
use anyhow::Result;
use mailgull::{
    ai, gmail, mail,
    model::*,
    native,
    oauth::Access,
    outbox,
    search::{Index, Page, Sort},
    store::{Store, account_path, base, private_dir},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IconLocation {
    Dock,
    MenuBar,
    #[default]
    #[serde(other)]
    Both,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Directory {
    pub active: String,
    pub accounts: Vec<String>,
    #[serde(default)]
    pub icons: IconLocation,
    #[serde(default)]
    pub menu_status: bool,
}
const RETIRED_ACCOUNT: &str = "demo@mailgull.test";
pub const LOCAL: &str = "local";
impl Directory {
    pub fn load() -> Result<Self> {
        let path = base().join("accounts.json");
        if !path.exists() {
            return Ok(Self {
                active: LOCAL.into(),
                accounts: vec![LOCAL.into()],
                ..Self::default()
            });
        }
        let mut d: Self = serde_json::from_slice(&std::fs::read(path)?)?;
        // Preserve the old database on disk, but never start a network worker for it.
        d.accounts
            .retain(|id| !id.eq_ignore_ascii_case(RETIRED_ACCOUNT));
        if !d.accounts.iter().any(|s| s == LOCAL) {
            d.accounts.push(LOCAL.into());
        }
        if !d.accounts.contains(&d.active) {
            d.active = LOCAL.into();
        }
        Ok(d)
    }
    pub fn save(&self) -> Result<()> {
        private_dir(&base())?;
        let path = base().join(format!(".accounts-{}.json", unique()));
        std::fs::write(&path, serde_json::to_vec(self)?)?;
        std::fs::rename(path, base().join("accounts.json"))?;
        Ok(())
    }
}
pub fn open_account(name: &str) -> Result<Store> {
    anyhow::ensure!(!name.eq_ignore_ascii_case(RETIRED_ACCOUNT), "该账号已停用");
    let db = Store::open(&account_path(name))?;
    if db.get("settings")?.is_none() {
        db.save_settings(&Settings::with_account(name))?;
    }
    anyhow::ensure!(db.settings()?.account == name, "账号与本地缓存不匹配");
    Ok(db)
}
#[derive(Debug)]
pub enum Event {
    Search {
        generation: u64,
        result: Result<Page, String>,
        start: Instant,
    },
    Connected(String),
    MailLogin(String, Result<Option<String>, String>),
    RemotePreferences,
    DraftResult(String, Result<(String, String), String>),
    Changed,
    Status(String),
    Error(String),
    Syncing,
    SyncFailed {
        reason: String,
        retrying: bool,
    },
    Synced(usize),
    Candidates(Vec<String>),
    Chunk(u64, String),
    Completed(u64, ai::Task, String, Vec<i64>),
    AiError(u64, String),
    Preferences(String),
    Imported(mailgull::mime::ImportStats),
    UpdateChecked {
        manual: bool,
        result: Result<mailgull::update::CheckResult, String>,
    },
    UpdateProgress {
        downloaded: u64,
        total: u64,
    },
    UpdateInstalled(Result<String, String>),
}
pub type Sender = async_channel::Sender<(String, Event)>;
pub fn report(tx: &Sender, account: &str, event: Event) {
    let _ = tx.try_send((account.to_owned(), event));
}
pub fn background(
    account: String,
    tx: Sender,
    job: impl FnOnce() -> Result<Event> + Send + 'static,
) {
    thread::spawn(move || {
        report(
            &tx,
            &account,
            job().unwrap_or_else(|e| Event::Error(e.to_string())),
        );
    });
}
pub struct Request {
    pub q: String,
    pub offset: usize,
    pub sort: Sort,
    pub start: Instant,
    pub generation: u64,
}
// Ranking can scatter the first 50 hits over many mail pages. Read only the
// flags of recent messages to bring those pages into the OS file cache while
// the search worker loads its narrow index. No preview or ranking is cached.
fn read_recent_pages(
    path: &std::path::Path,
    serial: &AtomicU64,
    until: Instant,
) -> rusqlite::Result<usize> {
    use rusqlite::{Connection, OpenFlags};
    let cancelled = || serial.load(Ordering::Acquire) > 1 || Instant::now() >= until;
    if cancelled() {
        return Ok(0);
    }
    let reader = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    reader.busy_timeout(Duration::ZERO)?;
    reader.execute_batch("PRAGMA mmap_size=536870912; PRAGMA cache_size=-1024;")?;
    let mut stmt = reader.prepare(
        "SELECT flags FROM mail INDEXED BY by_time ORDER BY ts DESC,id DESC LIMIT 16384",
    )?;
    let mut rows = stmt.query([])?;
    let mut count = 0;
    while !cancelled() && rows.next()?.is_some() {
        count += 1;
    }
    Ok(count)
}

pub struct Searcher {
    channel: mpsc::Sender<Request>,
    pub serial: Arc<AtomicU64>,
}
impl Searcher {
    pub fn new(path: PathBuf, account: String, tx: Sender) -> Self {
        let (channel, rx) = mpsc::channel::<Request>();
        let serial = Arc::new(AtomicU64::new(0));
        let generation = serial.clone();
        thread::spawn(move || {
            // The searcher is on the critical path of user input. Mail sync and
            // importing run on separate, standard-priority workers.
            unsafe {
                libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INITIATED, 0);
            }
            let run = || -> Result<()> {
                let mut db = Store::open(&path)?;
                if path.metadata().is_ok_and(|m| m.len() >= 16 << 20) {
                    let file = path.clone();
                    let serial = generation.clone();
                    let until = Instant::now() + Duration::from_millis(60);
                    // Optional, and never awaited by input, rendering or sync.
                    let _ = thread::Builder::new().spawn(move || {
                        let _ = read_recent_pages(&file, &serial, until);
                    });
                }
                let mut index = Index::load(&db)?;
                while let Ok(mut r) = rx.recv() {
                    while let Ok(next) = rx.try_recv() {
                        r = next;
                    }
                    index.cancel_when_changed(&mut db, generation.clone(), r.generation)?;
                    let result = index
                        .page(&db, &r.q, r.sort, r.offset, 50)
                        .map_err(|e| e.to_string());
                    if generation.load(Ordering::Acquire) == r.generation {
                        report(
                            &tx,
                            &account,
                            Event::Search {
                                generation: r.generation,
                                result,
                                start: r.start,
                            },
                        );
                    }
                }
                Ok(())
            };
            if let Err(e) = run() {
                report(&tx, &account, Event::Error(e.to_string()));
            }
        });
        Self { channel, serial }
    }
    pub fn submit(&self, q: String, sort: Sort, offset: usize) -> u64 {
        let start = Instant::now();
        let generation = self.serial.fetch_add(1, Ordering::AcqRel) + 1;
        #[cfg(feature = "ui-tests")]
        native::trace(generation, true);
        let _ = self.channel.send(Request {
            q,
            offset,
            sort,
            start,
            generation,
        });
        generation
    }
}
impl Drop for Searcher {
    fn drop(&mut self) {
        // Also stop a speculative read if the account closes before its first query.
        self.serial.store(u64::MAX, Ordering::Release);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SyncState {
    Connecting,
    Syncing,
    Synced,
    Paused,
}

pub struct Jobs {
    pub sync: SyncState,
    stop: Arc<AtomicBool>,
    wake: mpsc::Sender<()>,
    credentials: Arc<AtomicU64>,
}
impl Drop for Jobs {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.wake.send(());
    }
}
impl Jobs {
    pub fn reauthorized(&self) {
        self.credentials.fetch_add(1, Ordering::Release);
        self.refresh();
    }
    pub fn refresh(&self) {
        let _ = self.wake.send(());
    }
    pub fn start(name: String, tx: Sender) -> Self {
        let (wake, requests) = mpsc::channel::<()>();
        let credentials = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        // Keep server-side IMAP mutations outside a folder snapshot. SMTP
        // delivery remains independent, even during a long initial download.
        let mailbox_gate = Arc::new(std::sync::Mutex::new(()));
        if name != LOCAL {
            let mailbox_gate = mailbox_gate.clone();
            let stop = stop.clone();
            let credentials = credentials.clone();
            let tx = tx.clone();
            let account = name.clone();
            thread::spawn(move || {
                let run = || -> Result<()> {
                    let mut db = open_account(&account)?;
                    let mut api = Access::new(&db.settings()?);
                    let mut last_prefs = 0;
                    let mut version = 0;
                    while !stop.load(Ordering::Acquire) {
                        let updated = credentials.load(Ordering::Acquire);
                        if updated != version {
                            api = Access::new(&db.settings()?);
                            version = updated;
                            last_prefs = 0;
                        }
                        let profile = db.settings()?;
                        report(&tx, &account, Event::Syncing);
                        if profile.mail.is_none()
                            && now() - last_prefs >= 900
                            && gmail::load_preferences(&db, &mut api).is_ok()
                        {
                            last_prefs = now();
                            report(&tx, &account, Event::RemotePreferences);
                        }
                        let first = profile.mail.is_none()
                            && db.get("history_id")?.unwrap_or_default().is_empty();
                        let mut last = Instant::now();
                        let progress = |n| {
                            if n > 0 && last.elapsed() > Duration::from_millis(1200) {
                                report(&tx, &account, Event::Changed);
                                report(&tx, &account, Event::Status(format!("已同步 {n} 封")));
                                last = Instant::now();
                            }
                            !stop.load(Ordering::Acquire)
                                && credentials.load(Ordering::Acquire) == version
                        };
                        let result = if profile.mail.is_some() {
                            let _lock = mailbox_gate
                                .lock()
                                .map_err(|_| anyhow::anyhow!("同步状态异常"))?;
                            mail::sync(&db, &profile, progress)
                        } else {
                            gmail::sync(&db, &mut api, progress).map(mail::Stats::from)
                        };
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        if credentials.load(Ordering::Acquire) != version {
                            continue;
                        }
                        let mut wait = 75;
                        match result {
                            Ok(stats) => {
                                if stats.full {
                                    wait = 2;
                                    if stats.checked >= 4096 && !stop.load(Ordering::Acquire) {
                                        report(
                                            &tx,
                                            &account,
                                            Event::Status("正在整理搜索索引…".into()),
                                        );
                                        if let Err(e) = db.optimize_search() {
                                            report(
                                                &tx,
                                                &account,
                                                Event::Error(format!("索引整理未完成 · {e}")),
                                            );
                                        }
                                    }
                                }
                                if !first
                                    && !(profile.mail.is_some() && stats.full)
                                    && stats.added > 0
                                    && db.settings()?.notifications
                                {
                                    native::notify(
                                        "MailGull",
                                        &format!("收到 {} 封新邮件", stats.added),
                                        &format!("new-{account}"),
                                        0.,
                                    );
                                }
                                report(&tx, &account, Event::Synced(stats.checked));
                                if stats.skipped > 0 {
                                    report(
                                        &tx,
                                        &account,
                                        Event::Status(format!(
                                            "已跳过 {} 封超大邮件",
                                            stats.skipped
                                        )),
                                    );
                                }
                            }
                            Err(e) => {
                                report(
                                    &tx,
                                    &account,
                                    Event::SyncFailed {
                                        reason: format!("{e:#}"),
                                        retrying: true,
                                    },
                                );
                                wait = 120;
                            }
                        }
                        if matches!(
                            requests.recv_timeout(Duration::from_secs(wait)),
                            Err(mpsc::RecvTimeoutError::Disconnected)
                        ) {
                            break;
                        }
                        while requests.try_recv().is_ok() {}
                    }
                    Ok(())
                };
                if let Err(e) = run() {
                    report(
                        &tx,
                        &account,
                        Event::SyncFailed {
                            reason: e.to_string(),
                            retrying: false,
                        },
                    );
                }
            });
        }
        let sync_after_move = wake.clone();
        let local_stop = stop.clone();
        let local_credentials = credentials.clone();
        thread::spawn(move || {
            let run = || -> Result<()> {
                let db = open_account(&name)?;
                let remote = name != LOCAL;
                let mut profile = db.settings()?;
                let mut api = Access::new(&profile);
                outbox::reset_interrupted(&db)?;
                let mut last = String::new();
                let mut reminder_version = -1;
                let mut next_check = 0;
                let mut version = 0;
                while !local_stop.load(Ordering::Acquire) {
                    let updated = local_credentials.load(Ordering::Acquire);
                    if updated != version {
                        profile = db.settings()?;
                        api = Access::new(&profile);
                        version = updated;
                    }
                    let data_version = db
                        .conn
                        .query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))?;
                    if data_version != reminder_version || now() >= next_check {
                        let updates = db.reminder_changes(now())?;
                        if !updates.is_empty() {
                            report(&tx, &name, Event::Changed);
                        }
                        for (key, when) in updates {
                            remind(&name, &key, when);
                        }
                        next_check = now() + 60;
                        reminder_version = data_version;
                    }
                    if db.wake_snoozed(remote && profile.mail.is_none())? > 0 {
                        report(&tx, &name, Event::Changed);
                        if db.settings()?.notifications {
                            native::notify(
                                "稍后提醒",
                                "邮件已回到收件箱",
                                &format!("wake-{name}"),
                                0.,
                            );
                        }
                    }
                    if remote {
                        let mut issues_resolved = false;
                        let mut delivery = mail::Delivery::default();
                        for _ in 0..10 {
                            if local_stop.load(Ordering::Acquire) {
                                break;
                            }
                            if version != local_credentials.load(Ordering::Acquire) {
                                break;
                            }
                            let result = if profile.mail.is_some() {
                                let permission = mailbox_gate.try_lock().ok();
                                delivery.process_next(&db, &profile, permission.is_some())
                            } else {
                                outbox::process_next(&db, &mut api)
                            };
                            match result {
                                Ok(Some(kind)) => {
                                    if kind == "send" || kind == "vacation" {
                                        report(
                                            &tx,
                                            &name,
                                            Event::Status(if kind == "send" {
                                                "已发送".into()
                                            } else {
                                                "自动回复已同步".into()
                                            }),
                                        );
                                        report(&tx, &name, Event::Changed);
                                    } else if kind == "local-only" {
                                        report(
                                            &tx,
                                            &name,
                                            Event::Status(
                                                "服务器未支持此操作，已在本机更新".into(),
                                            ),
                                        );
                                        report(&tx, &name, Event::Changed);
                                    } else if !last.is_empty() {
                                        issues_resolved = true;
                                    }
                                    last.clear();
                                }
                                Ok(None) => break,
                                Err(e) => {
                                    report(&tx, &name, Event::Changed);
                                    if e.to_string() != last {
                                        last = e.to_string();
                                        report(&tx, &name, Event::Error(last.clone()));
                                    }
                                    break;
                                }
                            }
                        }
                        if delivery.needs_refresh {
                            let _ = sync_after_move.send(());
                        }
                        if issues_resolved {
                            report(&tx, &name, Event::Changed);
                        }
                    }
                    thread::sleep(Duration::from_secs(1));
                }
                Ok(())
            };
            if let Err(e) = run() {
                report(&tx, &name, Event::Error(e.to_string()));
            }
        });
        Self {
            sync: SyncState::Connecting,
            stop,
            wake,
            credentials,
        }
    }
}
pub fn remind(account: &str, key: &str, due: Option<i64>) {
    use sha2::{Digest, Sha256};
    let id = format!("card-{:x}", Sha256::digest(format!("{account}\0{key}")));
    if let Some(timestamp) = due {
        let kind = key.split(':').next().unwrap_or("邮件");
        native::notify(
            "MailGull 提醒",
            &format!("你的{kind}即将到期，打开邮件查看详情"),
            &id,
            (timestamp - now() - 3600).max(1) as f64,
        );
    } else {
        native::cancel_notification(&id);
    }
}
pub type Workers = BTreeMap<String, Jobs>;
pub fn run_ai(
    tx: Sender,
    settings: Settings,
    action: ai::Task,
    task_id: u64,
    cancel: Arc<AtomicU64>,
    input: String,
    ids: Vec<i64>,
) {
    let account = settings.account.clone();
    thread::spawn(move || {
        let work = || -> Result<String> {
            let db = open_account(&account)?;
            let mut sources = vec![];
            for &id in ids.iter().take(40) {
                sources.push(db.message(id)?);
            }
            if cancel.load(Ordering::Acquire) != task_id {
                anyhow::bail!("已取消");
            }
            let key = if settings.model_key_saved {
                native::secret(&ai::key(&account, &settings.model_url))?.unwrap_or_default()
            } else {
                String::new()
            };
            if cancel.load(Ordering::Acquire) != task_id {
                anyhow::bail!("已取消");
            }
            ai::run(&settings, &key, action, &input, &sources, |s| {
                if cancel.load(Ordering::Acquire) != task_id {
                    return false;
                }
                report(&tx, &account, Event::Chunk(task_id, s.to_string()));
                true
            })
        };
        let result = match work() {
            Ok(out) => Event::Completed(task_id, action, out, ids),
            Err(e) => Event::AiError(task_id, e.to_string()),
        };
        report(&tx, &account, result);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_prefetch_is_bounded_read_only_and_cancelled() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("mailgull-read-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let file = dir.join("cache.sqlite");
        let serial = AtomicU64::new(1);
        let deadline = || Instant::now() + Duration::from_secs(10);
        // Reading a disconnected or moved account never recreates a database.
        assert!(read_recent_pages(&file, &serial, deadline()).is_err());
        assert!(!file.exists());
        let db = rusqlite::Connection::open(&file)?;
        db.execute_batch(
            "CREATE TABLE mail(id INTEGER PRIMARY KEY,ts INTEGER,flags INTEGER);
             CREATE INDEX by_time ON mail(ts DESC,id DESC);
             WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<17000)
             INSERT INTO mail SELECT n,n%3,n FROM ids;",
        )?;
        let initial: i64 = db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        assert_eq!(read_recent_pages(&file, &serial, deadline())?, 16384);
        assert_eq!(read_recent_pages(&file, &serial, Instant::now())?, 0);
        let before_input = Arc::new(AtomicU64::new(0));
        let (channel, _rx) = mpsc::channel();
        drop(Searcher {
            channel,
            serial: before_input.clone(),
        });
        assert_eq!(read_recent_pages(&file, &before_input, deadline())?, 0);
        serial.store(2, Ordering::Release);
        assert_eq!(read_recent_pages(&file, &serial, deadline())?, 0);
        assert_eq!(
            initial,
            db.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))?
        );
        drop(db);
        std::fs::remove_file(file)?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/qa/runtime.rs"]
mod isolation;
