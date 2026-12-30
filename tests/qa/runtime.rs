use super::*;
use std::fs;

#[test]
fn isolated_account_directory() -> Result<()> {
    // A child test process keeps MAILGULL_HOME private even with parallel libtest.
    const CHILD: &str = "MAILGULL_RUNTIME_TEST_HOME";
    if std::env::var_os(CHILD).is_none() {
        let root = std::env::temp_dir().join(unique());
        fs::create_dir(&root)?;
        let result = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "runtime::isolation::isolated_account_directory",
                "--nocapture",
            ])
            .env(CHILD, &root)
            .env("HOME", &root)
            .env("MAILGULL_HOME", &root)
            .output()?;
        fs::remove_dir_all(&root)?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8(result.stdout)?.contains("1 passed"));
        return Ok(());
    }
    let root = base();
    assert_eq!(root, PathBuf::from(std::env::var_os(CHILD).unwrap()));
    let path = root.join("accounts.json");
    let empty = Directory::load()?;
    assert_eq!(empty.active, LOCAL);
    assert_eq!(empty.accounts, [LOCAL]);
    assert!(empty.icons == IconLocation::Both && !empty.menu_status);
    fs::write(&path, br#"{"active":"local","accounts":["local"]}"#)?;
    let legacy = Directory::load()?;
    assert!(legacy.icons == IconLocation::Both && !legacy.menu_status);
    crate::ui::Startup::load()?;
    let local = open_account(LOCAL)?;
    assert!(local.ids("SELECT id FROM mail", [])?.is_empty());
    assert_eq!(local.settings()?.account, LOCAL);
    let name = "person@example.test";
    let archived = account_path(RETIRED_ACCOUNT);
    private_dir(archived.parent().unwrap())?;
    fs::write(&archived, "leave old storage untouched")?;
    for old in [RETIRED_ACCOUNT.to_owned(), RETIRED_ACCOUNT.to_uppercase()] {
        Directory {
            active: old.clone(),
            accounts: vec![old.clone(), name.into()],
            ..Directory::default()
        }
        .save()?;
        let directory = Directory::load()?;
        assert_eq!(directory.active, LOCAL);
        assert_eq!(directory.accounts, [name, LOCAL]);
        assert!(open_account(&old).is_err());
        assert_eq!(
            fs::read_to_string(&archived)?,
            "leave old storage untouched"
        );
    }
    Directory {
        active: name.into(),
        accounts: vec![name.into(), RETIRED_ACCOUNT.into(), LOCAL.into()],
        icons: IconLocation::MenuBar,
        menu_status: true,
    }
    .save()?;
    let real = Directory::load()?;
    assert_eq!(real.active, name);
    assert_eq!(real.accounts, [name, LOCAL]);
    assert!(real.icons == IconLocation::MenuBar && real.menu_status);
    real.save()?;
    assert!(!fs::read_to_string(&path)?.contains(RETIRED_ACCOUNT));
    let wrong = open_account(name)?;
    wrong.save_settings(&Settings::with_account("other@example.test"))?;
    assert!(open_account(name).is_err());
    worker_failures(name, &local)?;
    fs::write(&path, b"{malformed")?;
    assert!(crate::ui::Startup::load().is_err());
    assert!(Directory::load().is_err());
    assert_eq!(fs::read(path)?, b"{malformed");
    Ok(())
}

// All disk access below is confined to the child process's temporary home.
fn worker_failures(name: &str, local: &Store) -> Result<()> {
    let (tx, rx) = async_channel::unbounded();
    let next = || -> Result<(String, Event)> {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(event) = rx.try_recv() {
                return Ok(event);
            }
            anyhow::ensure!(Instant::now() < until, "background task timed out");
            thread::sleep(Duration::from_millis(5));
        }
    };
    let jobs = Jobs::start(name.into(), tx.clone());
    let mut stopped = false;
    for _ in 0..2 {
        let (account, event) = next()?;
        assert_eq!(account, name);
        match event {
            Event::SyncFailed {
                reason,
                retrying: false,
            } => {
                assert!(!stopped && reason.contains("本地缓存不匹配"));
                stopped = true;
            }
            Event::Error(e) => assert!(e.contains("本地缓存不匹配")),
            other => panic!("unexpected worker result {other:?}"),
        }
    }
    assert!(stopped);
    drop(jobs);
    let invalid = base().join("not-a-database.sqlite");
    fs::write(&invalid, b"not SQLite")?;
    let search = Searcher::new(invalid, LOCAL.into(), tx.clone());
    search.submit("hello".into(), Sort::Recent, 0);
    assert!(matches!(next()?, (account, Event::Error(_)) if account==LOCAL));
    run_ai(
        tx.clone(),
        local.settings()?,
        ai::Task::Summary,
        1,
        Arc::new(AtomicU64::new(2)),
        String::new(),
        vec![],
    );
    assert!(matches!(next()?,(account, Event::AiError(1,e)) if account==LOCAL && e=="已取消"));
    // Deliberately grow the DB file without allocating a huge message corpus.
    local.conn.execute_batch(
        "CREATE TABLE filler(data BLOB);
        INSERT INTO filler VALUES(zeroblob(16777216)); PRAGMA wal_checkpoint(TRUNCATE);",
    )?;
    let search = Searcher::new(account_path(LOCAL), LOCAL.into(), tx);
    let latest = search.submit("is:unread".into(), Sort::Recent, 0);
    assert!(
        matches!(next()?,(_,Event::Search{generation,result:Ok(page),..}) if generation==latest && page.rows.is_empty())
    );
    Ok(())
}
