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
    }
    .save()?;
    let real = Directory::load()?;
    assert_eq!(real.active, name);
    assert_eq!(real.accounts, [name, LOCAL]);
    real.save()?;
    assert!(!fs::read_to_string(&path)?.contains(RETIRED_ACCOUNT));
    let wrong = open_account(name)?;
    wrong.save_settings(&Settings::with_account("other@example.test"))?;
    assert!(open_account(name).is_err());
    fs::write(&path, b"{malformed")?;
    assert!(Directory::load().is_err());
    assert_eq!(fs::read(path)?, b"{malformed");
    Ok(())
}
