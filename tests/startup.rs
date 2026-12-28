//! Startup failures must not fall through to a signed-in GUI session.
use anyhow::Result;
use std::{fs, os::fd::AsRawFd, path::PathBuf, process::Command};

struct Home(PathBuf);
impl Home {
    fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(mailgull::model::unique());
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
    fn app(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_mailgull"));
        cmd.current_dir(&self.0)
            .env("HOME", &self.0)
            .env("CFFIXED_USER_HOME", &self.0)
            .env("MAILGULL_HOME", &self.0)
            .env("MAILGULL_BENCH_DB", self.0.join("missing.sqlite"));
        cmd
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn retired_shortcut_never_opens_the_default_mailbox() -> Result<()> {
    let home = Home::new()?;
    for flag in ["--demo", "--unused"] {
        let output = home.app().arg(flag).output()?;
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8(output.stderr)?.contains("已停用"));
        assert_eq!(fs::read_dir(&home.0)?.count(), 0);
    }
    Ok(())
}

#[cfg(not(feature = "ui-tests"))]
#[test]
fn production_rejects_diagnostics_before_opening_a_mailbox() -> Result<()> {
    let home = Home::new()?;
    for flag in [
        "--self-check",
        "--ui-test",
        "--bench-ui",
        "--bench-offscreen",
    ] {
        let output = home.app().arg(flag).output()?;
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(fs::read_dir(&home.0)?.count(), 0);
    }
    Ok(())
}

#[cfg(feature = "ui-tests")]
#[test]
fn diagnostics_require_an_explicit_empty_home() -> Result<()> {
    let home = Home::new()?;
    let dir = home.0.join("accounts.json");
    fs::write(&dir, "preserve me")?;
    for flag in ["--self-check", "--ui-test"] {
        for absent in [false, true] {
            let mut cmd = home.app();
            if absent {
                cmd.env_remove("MAILGULL_HOME");
            }
            let output = cmd.arg(flag).output()?;
            assert_eq!(output.status.code(), Some(2));
            assert!(String::from_utf8(output.stderr)?.contains("MAILGULL_HOME"));
        }
    }
    assert_eq!(fs::read_to_string(dir)?, "preserve me");
    assert_eq!(fs::read_dir(&home.0)?.count(), 1);
    Ok(())
}

#[test]
fn single_instance_lock_preserves_the_original_owner() -> Result<()> {
    let home = Home::new()?;
    let path = home.0.join("instance.lock");
    fs::write(&path, "prior owner")?;
    let owner = fs::File::open(&path)?;
    assert_eq!(
        unsafe { libc::flock(owner.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
        0
    );
    let output = home.app().arg("-psn_0_1").output()?;
    assert!(String::from_utf8(output.stderr)?.contains("已在运行"));
    assert_eq!(fs::read_to_string(path)?, "prior owner");
    assert!(!home.0.join("accounts").exists());
    Ok(())
}

#[test]
fn failed_startup_never_creates_a_benchmark_database_or_truncates_a_directory() -> Result<()> {
    let home = Home::new()?;
    #[cfg(feature = "ui-tests")]
    {
        let output = home.app().arg("--bench-ui").output()?;
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8(output.stderr)?.contains("基准数据库"));
        assert_eq!(fs::read_dir(&home.0)?.count(), 0);
    }
    let path = home.0.join("instance.lock");
    fs::create_dir(&path)?;
    let output = home.app().output()?;
    assert_eq!(output.status.code(), Some(1));
    assert!(path.is_dir());
    let file = home.0.join("plain-file");
    fs::write(&file, "keep")?;
    let output = home.app().env("MAILGULL_HOME", &file).output()?;
    assert!(!output.stderr.is_empty());
    assert_eq!(fs::read_to_string(file)?, "keep");
    Ok(())
}

#[cfg(feature = "ui-tests")]
#[test]
fn damaged_account_directory_uses_the_isolated_startup_alert() -> Result<()> {
    let home = Home::new()?;
    let accounts = home.0.join("accounts.json");
    fs::write(&accounts, "broken directory")?;
    let output = home.app().env("MAILGULL_QA_PLATFORM", "1").output()?;
    assert_eq!(output.status.code(), Some(1));
    assert!(fs::read_to_string(home.0.join("qa-startup-error"))?.contains("原文件已保留"));
    assert_eq!(fs::read_to_string(accounts)?, "broken directory");
    Ok(())
}

#[cfg(feature = "ui-tests")]
#[test]
fn benchmark_will_not_open_an_unmarked_protocol_database() -> Result<()> {
    use mailgull::{
        mail::{Provider, Receive},
        model::Settings,
        store::Store,
    };
    let home = Home::new()?;
    let failed = home
        .app()
        .env_remove("MAILGULL_BENCH_DB")
        .arg("--bench-ui")
        .output()?;
    assert_eq!(failed.status.code(), Some(1));
    let address = "real@example.test";
    let file = home.0.join("existing.sqlite");
    let store = Store::open(&file)?;
    let mut settings = Settings::with_account(address);
    settings.mail = Some(Provider::Custom.config(address, Receive::Imap));
    store.save_settings(&settings)?;
    let output = home
        .app()
        .env("MAILGULL_BENCH_DB", file)
        .arg("--bench-ui")
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8(output.stderr)?.contains("合成普通邮箱"));
    assert_eq!(store.settings()?.account, address);
    assert!(store.ids("SELECT id FROM mail", [])?.is_empty());
    Ok(())
}

#[cfg(feature = "ui-tests")]
#[test]
fn hidden_window_drives_search_and_post_paint_callbacks() -> Result<()> {
    use mailgull::{
        mail::{Provider, Receive},
        model::*,
        store::Store,
    };
    let home = Home::new()?;
    let address = "mailgull@example.test";
    let file = home.0.join("bench.sqlite");
    let store = Store::open(&file)?;
    let mut settings = Settings::with_account(address);
    settings.mail = Some(Provider::Custom.config(address, Receive::Imap));
    store.save_settings(&settings)?;
    store.set("fixture", "mixed-v2")?;
    // Every benchmark query must return a full first page. This small database
    // is a functional check, not the 100,000-message performance measurement.
    store.transaction(|db| {
        for i in 0..55 {
            db.upsert(&Message {
                uid: format!("item-{i}"),
                thread: format!("t{i}"),
                ts: now() - i,
                subject: format!("Review {i}"),
                from: "member42@example.test".into(),
                text: "本月电子发票 付款 报销材料 project delivery team12".into(),
                labels: ["INBOX", "UNREAD", "CATEGORY_UPDATES", "IMPORTANT"]
                    .map(String::from)
                    .to_vec(),
                parts: vec![Part {
                    name: "report.pdf".into(),
                    mime: "application/pdf".into(),
                    ..Default::default()
                }],
                ..Default::default()
            })?;
        }
        Ok(())
    })?;
    drop(store);
    let empty = home.0.join("separate-home");
    fs::create_dir(&empty)?;
    let output = home
        .app()
        .args(["--ui-test", "--bench-ui"])
        .env("MAILGULL_BENCH_DB", file)
        .env("MAILGULL_HOME", &empty)
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = home.0.join("reports/ui.json");
    assert!(
        report.exists(),
        "no completed benchmark: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stats: serde_json::Value = serde_json::from_slice(&fs::read(report)?)?;
    assert_eq!(stats["warm"]["n"], 300);
    assert_eq!(
        stats["first"]["n"],
        stats["queries"].as_array().unwrap().len()
    );
    assert_eq!(stats["records"], 55);
    assert!(stats["warm"]["p50"].as_f64() <= stats["warm"]["p99"].as_f64());
    assert!(fs::read_dir(empty)?.next().is_none());
    Ok(())
}

#[test]
fn default_cache_path_respects_home_when_no_override_is_set() -> Result<()> {
    let home = Home::new()?;
    let lock = home
        .0
        .join("Library/Application Support/MailGull/instance.lock");
    fs::create_dir_all(&lock)?;
    let output = home
        .app()
        .env_remove("MAILGULL_HOME")
        .env("HOME", &home.0)
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8(output.stderr)?.contains("无法锁定"));
    assert!(lock.is_dir());
    Ok(())
}
