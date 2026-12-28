use anyhow::Result;
use mailgull::{
    draft_files,
    markup::{self, Amp, AmpField},
    mime,
    model::{Draft, unique},
    rich::{self, Styles},
    store::Store,
};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Result<Self> {
        let dir = std::env::temp_dir().join(unique());
        fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn large_takeout_crosses_a_batch_boundary_then_replays_without_duplicates() -> Result<()> {
    let temp = Temp::new()?;
    let path = temp.0.join("mail.MBOX");
    let mut file = fs::File::create(&path)?;
    let labels = [
        "Sent Mail",
        "Drafts",
        "Spam",
        "Bin",
        "Muted",
        "category personal",
        "category_social",
        "Category Promotions",
        "category_updates",
        "Category Forums",
        "all mail",
        "read",
        "Research",
    ];
    for i in 0..257 {
        write!(
            file,
            "From example@example.test Thu Jan  1 00:00:00 1970\nFrom: a@example.test\nSubject: record-{i}\nMessage-ID: <{i}@example.test>\nX-Gmail-Labels: {}\n\nMessage {i}\n>From escaped\n",
            labels[i % labels.len()]
        )?;
    }
    drop(file);
    let oversized = temp.0.join("large.eml");
    fs::File::create(&oversized)?.set_len((64 << 20) + 1)?;
    let db = Store::memory()?;
    let mut batches = vec![];
    let report = mime::import_with_progress(
        &db,
        &[path.clone(), temp.0.clone(), oversized, temp.0.join("gone")],
        |p| batches.push((p.added, p.duplicates)),
    )?;
    assert_eq!(batches, [(256, 0)]);
    assert_eq!(
        (report.added, report.skipped, report.duplicates),
        (257, 3, 0)
    );
    let again = mime::import_with_progress(&db, &[path], |_| {})?;
    assert_eq!((again.added, again.duplicates), (0, 257));
    for (index, tag) in [
        "SENT",
        "DRAFT",
        "SPAM",
        "TRASH",
        "MUTED",
        "CATEGORY_PERSONAL",
        "CATEGORY_SOCIAL",
        "CATEGORY_PROMOTIONS",
        "CATEGORY_UPDATES",
        "CATEGORY_FORUMS",
    ]
    .iter()
    .enumerate()
    {
        let id = db.ids(
            "SELECT id FROM mail WHERE subject=?",
            [format!("record-{index}")],
        )?[0];
        let m = db.message(id)?;
        assert!(
            m.labels.iter().any(|v| v == tag),
            "{tag} missing: {:?}",
            m.labels
        );
        assert!(m.text.contains("From escaped"));
    }
    assert!(db.labels()?.iter().any(|(_, name)| name == "Research"));
    assert_eq!(mime::import(&db, &[])?, 0);
    assert!(mime::import(&db, std::slice::from_ref(&temp.0)).is_err());
    db.integrity()
}

#[test]
fn mime_alternatives_repeated_headers_and_inline_data_are_kept_separate() -> Result<()> {
    let raw = concat!(
        "From: a@example.test\r\nX-Label: one\r\nX-Label: two\r\n",
        "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=q\r\n\r\n",
        "--q\r\nContent-Type: text/plain\r\n\r\nPlain\r\n",
        "--q\r\nContent-Type: text/x-amp-html\r\n\r\n<amp-accordion>first</amp-accordion>\r\n",
        "--q\r\nContent-Type: text/x-amp-html\r\n\r\nsecond\r\n",
        "--q\r\nContent-Disposition: attachment; filename=\"opaque.bin\"\r\n\r\nunknown\r\n",
        "--q\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"doc.pdf\"\r\n\r\ninvalid pdf\r\n--q--\r\n"
    );
    let mail = mime::parse(raw.as_bytes())?;
    assert!(mail.amp.contains("first") && !mail.amp.contains("second"));
    assert_eq!(mail.headers["x-label"], "one, two");
    assert_eq!(mail.parts.len(), 2);
    assert_eq!(mail.parts[0].mime, "application/octet-stream");
    assert!(mail.text.contains("Plain") && !mail.text.contains("invalid pdf"));
    Ok(())
}

#[test]
fn links_and_attachment_names_retain_data_but_never_supply_file_paths() -> Result<()> {
    let url = url::Url::parse(
        "mailto:a+qa@example.test?to=b@example.test&cc=c@example.test&bcc=d@example.test&body=A%0D%0AB&attach=file:///tmp/mail&send=true",
    )?;
    let draft = mime::mailto(&url)?;
    assert_eq!(draft.to, "a+qa@example.test, b@example.test");
    assert_eq!(draft.bcc, "d@example.test");
    assert_eq!(draft.body, "A\nB");
    assert!(draft.files.is_empty());
    for bad in [
        "https://example.test",
        "mailto://evil.test/user",
        "mailto:user@example.test?subject=%0D%0Asecret",
    ] {
        assert!(mime::mailto(&url::Url::parse(bad)?).is_err());
    }
    assert_eq!(
        mime::addresses(r#""Alpha \"quoted\", Beta" <a@example.test>, b@example.test"#)?,
        ["a@example.test", "b@example.test"]
    );
    let parsed = mime::Unsubscribe::parse(&format!(
        "bad link, {}, <mailto:bad>, <mailto:news@example.test?subject=Stop&body=please>, <https://user:pass@example.test/>, <https://example.test/optout>",
        "x".repeat(8200)
    ))?;
    assert_eq!(
        (
            parsed.subject.as_str(),
            parsed.body.as_str(),
            parsed.https.as_str()
        ),
        ("Stop", "please", "https://example.test/optout")
    );
    assert_eq!(mime::safe_name("../..."), "附件.bin");
    for (ext, expect) in [
        ("JPEG", "image/jpeg"),
        ("png", "image/png"),
        ("gif", "image/gif"),
        ("webp", "image/webp"),
        ("csv", "text/csv"),
        ("ics", "text/calendar"),
        ("zip", "application/zip"),
        ("mp4", "video/mp4"),
        (
            "docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        (
            "xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ),
    ] {
        assert_eq!(
            mime::content_type(Path::new(&format!("sample.{ext}"))),
            expect
        );
    }
    Ok(())
}

#[test]
fn attachment_staging_rolls_back_earlier_copies_on_late_write_failure() -> Result<()> {
    use sha2::{Digest, Sha256};
    let home = Temp::new()?;
    let db = Store::open(&home.0.join("mail.sqlite"))?;
    let one = home.0.join("one.txt");
    let two = home.0.join("two.txt");
    fs::write(&one, "first")?;
    fs::write(&two, "second")?;
    let mut draft = Draft {
        to: "person@example.test".into(),
        ..Draft::blank()
    };
    assert!(draft_files::stage(&db, &draft, &[])?.is_empty());
    let dir = home.0.join("draft-files").join(&draft.id);
    fs::create_dir_all(&dir)?;
    let blocked = dir.join(format!("{:x}", Sha256::digest(b"second")));
    fs::write(&blocked, b"occupied")?;
    assert!(draft_files::stage(&db, &draft, &[one.clone(), two.clone()]).is_err());
    assert_eq!(fs::read_dir(&dir)?.count(), 1);
    assert_eq!(fs::read_to_string(&blocked)?, "occupied");
    assert_eq!(fs::read_to_string(&one)?, "first");
    draft.files = vec![one.clone()];
    assert!(draft_files::stage(&db, &draft, &[one])?.is_empty());
    assert!(mime::build(&draft, "bad", "id").is_err());
    draft.in_reply_to = "bad\nheader".into();
    assert!(mime::build(&draft, "a@example.test", "id@example.test").is_err());
    draft.in_reply_to.clear();
    fs::File::create(&two)?.set_len(draft_files::LIMIT + 1)?;
    draft.files = vec![two.clone()];
    assert!(
        mime::build(&draft, "a@example.test", "id@example.test")
            .unwrap_err()
            .to_string()
            .contains("25 MB")
    );
    draft.id = "../outside".into();
    assert!(draft_files::stage(&db, &draft, &[two]).is_err());
    Ok(())
}

#[test]
fn html_allows_only_matching_inline_images_and_safe_links() {
    let images = BTreeMap::from([("logo".into(), "data:image/png;base64,AA==".into())]);
    let html = markup::safe_html(
        r#"<img src="cid:logo" alt="Logo"><img src="cid:unknown" alt="missing">
        <a href="https://example.test/path?a=b&amp;c=2">ok</a><a href="https://user@example.test/">bad</a>
        <table><tr><td colspan="2" rowspan="200">content</td></tr></table>"#,
        &images,
    );
    assert!(html.contains("src=\"data:image/png;base64,AA==\"") && html.contains("【missing】"));
    assert!(html.contains("noreferrer noopener") && !html.contains("user@example"));
    assert!(html.contains("colspan=\"2\"") && !html.contains("rowspan="));
}

#[test]
fn dynamic_forms_are_bounded_and_enforce_choices_dates_and_lengths() {
    let mut form = Amp::decode(
        r#"<head><script>never</script></head><template><input name="hidden"></template>
        <input name="ok" type="checkbox" checked>
        <textarea name="memo" minlength="5">abc</textarea>
        <input type="radio" name="group" checked value="left"><input type="radio" name="group" checked value="right">
        <input type="radio" name="extra" aria-label="third">
        <select name="pick"><option value="">choose</option><option selected value="option"></option></select>
        <section>panel</section><amp-unsupported></amp-unsupported>"#,
    );
    assert!(form.limited && form.panels[0].0 == "详情 1");
    assert_eq!(form.fields.len(), 5);
    assert_eq!(form.fields[0].value, "yes");
    assert_eq!(form.fields[1].value, "abc");
    assert!(form.fields[1].invalid().is_some());
    assert_eq!(form.fields[2].value, "right");
    assert_eq!(form.fields[4].value, "option");
    form.fields[4].value = "forged".into();
    assert!(form.fields[4].invalid().is_some());
    let mut date = AmpField {
        kind: "date".into(),
        min: "2024-01-01".into(),
        max: "2024-12-31".into(),
        ..Default::default()
    };
    for (value, ok) in [
        ("2024-02-29", true),
        ("2023-02-29", false),
        ("2023-12-31", false),
        ("2025-01-01", false),
    ] {
        date.value = value.into();
        date.cycle();
        assert_eq!(date.invalid().is_none(), ok);
        assert_eq!(date.value, value);
    }
    let overflow = Amp::decode(&"<input name='x'>".repeat(45));
    assert!(overflow.limited && overflow.fields.len() == 30);
}

#[test]
fn inline_styles_respect_text_boundaries_and_hidden_nodes() {
    assert_eq!(rich::style("unsupported"), 0);
    let mut styles = Styles::from_alternative(
        "AB",
        "<span style='display:none'>hide</span><span style='font-style:oblique;text-decoration:underline solid'>AB</span>",
    );
    assert_eq!(styles.at(0), rich::ITALIC | rich::UNDERLINE);
    styles.replace(1..2, 1, rich::BOLD);
    assert_eq!(styles.at(0), rich::ITALIC | rich::UNDERLINE);
    assert_eq!(styles.at(1), rich::BOLD);
    styles.toggle(1..1, rich::STRIKE, 2);
    assert!(styles.valid("AB"));
    assert!(
        Styles::from_alternative("A", "<b>A plus more</b>")
            .0
            .is_empty()
    );
    assert!(Styles::from_alternative("", "<b>A</b>").0.is_empty());
    assert_eq!(styles.html("<"), "<pre>&lt;</pre>");
}

#[test]
fn rejected_urls_and_failed_attachment_replacement_leave_no_temporary_files() -> Result<()> {
    use mailgull::native::{open_https, write_attachment};
    for link in [
        "http://example.test",
        "file:///tmp/mail",
        "https://user:secret@example.test",
        "mailto:a@example.test",
    ] {
        assert!(open_https(link).is_err());
    }
    assert!(write_attachment(Path::new("/"), b"data").is_err());
    let temp = Temp::new()?;
    let dest = temp.0.join("existing");
    fs::create_dir(&dest)?;
    fs::write(dest.join("original"), b"unchanged")?;
    assert!(write_attachment(&dest, b"replace").is_err());
    assert_eq!(fs::read(dest.join("original"))?, b"unchanged");
    assert_eq!(temp.0.read_dir()?.count(), 1);
    Ok(())
}
