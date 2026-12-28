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
    let output = home.app().arg("--demo").output()?;
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8(output.stderr)?.contains("已停用"));
    assert_eq!(fs::read_dir(&home.0)?.count(), 0);
    Ok(())
}

#[test]
fn diagnostics_require_an_explicit_empty_home() -> Result<()> {
    let home = Home::new()?;
    let dir = home.0.join("accounts.json");
    fs::write(&dir, "preserve me")?;
    let mut flags = vec!["--self-check"];
    if cfg!(feature = "ui-tests") {
        flags.push("--ui-test");
    }
    for flag in flags {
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
    let output = home.app().output()?;
    assert!(String::from_utf8(output.stderr)?.contains("已在运行"));
    assert_eq!(fs::read_to_string(path)?, "prior owner");
    assert!(!home.0.join("accounts").exists());
    Ok(())
}

#[test]
fn failed_startup_never_creates_a_benchmark_database_or_truncates_a_directory() -> Result<()> {
    let home = Home::new()?;
    let output = home.app().arg("--bench-ui").output()?;
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8(output.stderr)?.contains("基准数据库"));
    assert_eq!(fs::read_dir(&home.0)?.count(), 0);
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
