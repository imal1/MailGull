//! Import through the same file URLs that macOS delivers to the window.
use super::*;
use mailgull::store::base;
use std::{
    fs,
    io::{BufWriter, Write},
};
use workflows::reject;

pub(super) async fn run(
    window: Handle,
    rx: &async_channel::Receiver<()>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let db = runtime::open_account(LOCAL)?;
    let initial = db.ids("SELECT COUNT(*) FROM mail", [])?[0];
    // Cancelling the sheet must do nothing. A regular file with an unsupported
    // extension must never be guessed to be a mail archive.
    action(window, Act::Import, cx)?;
    wait_for(window, cx, "cancel import", |a| !a.file_panel_open).await?;
    let invalid = base().join("note.txt");
    fs::write(&invalid, b"No import")?;
    reject(window, Act::ImportFiles(vec![invalid]), ".mbox", cx)?;
    let one = base().join("retry.EML");
    fs::write(&one,b"From: sender@example.test\r\nMessage-ID: <again@example.test>\r\nSubject: Retry\r\n\r\nHello")?;
    db.conn.execute_batch(
        "CREATE TRIGGER fail_import BEFORE INSERT ON mail
      BEGIN SELECT RAISE(ABORT,'blocked import'); END",
    )?;
    action(window, Act::ImportFiles(vec![one.clone()]), cx)?;
    wait_for(window, cx, "import write error", |a| {
        a.banner
            .as_ref()
            .is_some_and(|b| b.bad && b.message.contains("blocked import"))
    })
    .await?;
    db.conn.execute_batch("DROP TRIGGER fail_import")?;
    ensure!(db.ids("SELECT COUNT(*) FROM mail", [])? == [initial]);
    window.update(cx, |a, _, _| a.banner = None)?;
    let archive = base().join("本机归档.MBOX");
    let mut writer = BufWriter::new(fs::File::create(&archive)?);
    let body = "the quick brown fox jumps over the lazy dog ".repeat(18);
    for i in 0..4096 {
        writeln!(
            writer,
            "From sender@example.test Sat Jan  1 00:00:00 2022\nFrom: sender@example.test\nMessage-ID: <bulk-{i}@example.test>\nSubject: Import {i}\n\n{body} item{i}"
        )?;
    }
    writer.flush()?;
    drop(writer);
    let urls = [&archive, &one, &one]
        .into_iter()
        .map(|p| url::Url::from_file_path(p).unwrap().to_string())
        .collect();
    window.update(cx, |a, w, cx| a.open_urls(urls, w, cx))?;
    let deadline = Instant::now() + Duration::from_secs(40);
    while window.update(cx, |a, _, _| a.status != "已导入 4097 封")? {
        window.update(cx, |a, _, _| {
            if let Some(error) = a.banner.as_ref().filter(|b| b.bad) {
                bail!("bulk mail import: {}", error.message);
            }
            ensure!(Instant::now() < deadline, "import timeout: {}", a.status);
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor()
            .timer(Duration::from_millis(15))
            .await;
    }
    ensure!(window.update(cx, |a, _, _| {
        a.banner
            .as_ref()
            .is_some_and(|b| !b.bad && b.message.contains("1 封重复"))
    })?);
    ensure!(db.ids("SELECT COUNT(*) FROM mail", [])? == [initial + 4097]);
    action(window, Act::ChooseQuery("item4095".into()), cx)?;
    ready(window, rx, cx).await?;
    ensure!(window.update(cx, |a, _, _| a.page.rows.len() == 1
        && a.page.rows[0].subject == "Import 4095")?);
    db.integrity()
}
