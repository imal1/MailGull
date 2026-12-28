//! GitHub Release update checker, verified downloader, and atomic macOS bundle updater.
use crate::{model, native, store};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    cmp::Ordering,
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub const REPO: &str = "imal1/MailGull";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
pub const TOKEN_KEY: &str = "mailgull:github-token";
const LATEST_URL: &str = "https://api.github.com/repos/imal1/MailGull/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/imal1/MailGull/releases";
const BUNDLE_ID: &str = "app.mailgull.mac";
const APP_NAME: &str = "MailGull.app";
const ASSET_NAME: &str = "MailGull-arm64.zip";
const SUMS_NAME: &str = "SHA256SUMS";
const MAX_META_BYTES: usize = 2 << 20;
const MAX_ARCHIVE_BYTES: usize = 40 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl Version {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match trimmed.split_once('-') {
            Some((c, p)) if !p.is_empty() => (c, Some(p.to_owned())),
            Some(_) => return None,
            None => (trimmed, None),
        };
        let core = core.split_once('+').map_or(core, |(c, _)| c);
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next().unwrap_or("0").parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub version: String,
    pub name: String,
    pub notes: String,
    pub html_url: String,
    pub published_at: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub asset_sha256: Option<String>,
    pub sums_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckResult {
    UpToDate { latest: String },
    Available(Release),
}

pub fn has_token() -> bool {
    native::secret(TOKEN_KEY)
        .ok()
        .flatten()
        .is_some_and(|v| !v.trim().is_empty())
}

pub fn load_token() -> Result<String> {
    Ok(native::secret(TOKEN_KEY)?
        .unwrap_or_default()
        .trim()
        .to_owned())
}

pub fn save_token(token: &str) -> Result<()> {
    let clean = token.trim();
    ensure!(
        !clean.is_empty() && !clean.contains(['\r', '\n', '\0']),
        "GitHub 令牌格式无效"
    );
    native::put_secret(TOKEN_KEY, clean)
}

pub fn delete_token() -> Result<()> {
    native::delete_secret(TOKEN_KEY)
}

fn normalize_sha256(raw: &str) -> Option<String> {
    let hex = raw.trim().strip_prefix("sha256:").unwrap_or(raw.trim());
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

pub fn parse_sha256sums(body: &str, filename: &str) -> Option<String> {
    for line in body.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next().and_then(normalize_sha256) else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        let name = name.trim_start_matches('*');
        if name == filename || name.ends_with(&format!("/{filename}")) {
            return Some(hash);
        }
    }
    None
}

fn parse_release(json: &serde_json::Value, current: &str) -> Result<CheckResult> {
    ensure!(
        !json["draft"].as_bool().unwrap_or(false) && !json["prerelease"].as_bool().unwrap_or(false),
        "最新 Release 为草稿或预发布版本"
    );
    let tag = json["tag_name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("Release 缺少版本号")?;
    let remote = Version::parse(tag).with_context(|| format!("无法解析远端版本号 {tag}"))?;
    let local = Version::parse(current).with_context(|| format!("无法解析当前版本号 {current}"))?;
    if remote <= local {
        return Ok(CheckResult::UpToDate {
            latest: tag.to_owned(),
        });
    }
    let assets = json["assets"]
        .as_array()
        .context("Release 缺少安装包附件列表")?;
    let archive = assets
        .iter()
        .find(|a| a["name"].as_str() == Some(ASSET_NAME))
        .with_context(|| format!("Release {tag} 中未找到 {ASSET_NAME}"))?;
    let asset_url = archive["url"]
        .as_str()
        .filter(|s| !s.is_empty())
        .context("Release 附件缺少 API 下载地址")?
        .to_owned();
    let asset_size = archive["size"].as_u64().unwrap_or(0);
    ensure!(
        asset_size > 0 && asset_size <= MAX_ARCHIVE_BYTES as u64,
        "安装包体积异常（{} 字节）",
        asset_size
    );
    let asset_sha256 = archive["digest"].as_str().and_then(normalize_sha256);
    let sums_url = assets
        .iter()
        .find(|a| a["name"].as_str() == Some(SUMS_NAME))
        .and_then(|a| a["url"].as_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let html_url = json["html_url"]
        .as_str()
        .filter(|u| u.starts_with("https://github.com/imal1/MailGull/"))
        .unwrap_or(RELEASES_PAGE)
        .to_owned();
    let name = json["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(tag)
        .to_owned();
    let notes = json["body"]
        .as_str()
        .map(|s| model::compact(s, 220))
        .unwrap_or_default();
    let published_at = json["published_at"].as_str().unwrap_or("").to_owned();
    Ok(CheckResult::Available(Release {
        tag: tag.to_owned(),
        version: tag.trim_start_matches(['v', 'V']).to_owned(),
        name,
        notes,
        html_url,
        published_at,
        asset_url,
        asset_size,
        asset_sha256,
        sums_url,
    }))
}

fn fetch<'a>(
    url: &str,
    token: &str,
    accept: &str,
    cap: usize,
    stream: Option<&'a mut native::Chunk<'a>>,
    allow_local: bool,
) -> Result<native::Fetch> {
    #[cfg(test)]
    if allow_local {
        return native::fetch_github_local(url, token, accept, cap, stream);
    }
    let _ = allow_local;
    native::fetch_github(url, token, accept, cap, stream)
}

fn check_at(url: &str, current: &str, token: &str, allow_local: bool) -> Result<CheckResult> {
    let resp = fetch(
        url,
        token,
        "application/vnd.github+json",
        MAX_META_BYTES,
        None,
        allow_local,
    )?;
    match resp.status {
        200..300 => {
            let json: serde_json::Value =
                serde_json::from_slice(&resp.bytes).context("GitHub Release 响应格式无效")?;
            parse_release(&json, current)
        }
        401 | 403 if token.is_empty() => {
            bail!(
                "无法访问 GitHub Release（HTTP {}），请在设置中填写 GitHub 令牌或稍后重试",
                resp.status
            )
        }
        401 | 403 => bail!(
            "GitHub 令牌无效或缺少 Releases 读取权限（HTTP {}）",
            resp.status
        ),
        404 if token.is_empty() => {
            bail!("未找到公开 Release（HTTP 404）；若仓库为私有，请在设置中填写 GitHub 令牌")
        }
        404 => bail!("仓库暂无已发布的正式 Release（HTTP 404）"),
        code => bail!("检查更新失败（HTTP {code}）"),
    }
}

pub fn check(token: &str) -> Result<CheckResult> {
    check_at(LATEST_URL, CURRENT, token, false)
}

fn fetch_asset_following_once(
    url: &str,
    token: &str,
    cap: usize,
    allow_local: bool,
    mut on_chunk: impl FnMut(&[u8]) -> bool + Send,
) -> Result<()> {
    let mut chunk_ref: &mut native::Chunk<'_> = &mut on_chunk;
    let first = fetch(
        url,
        token,
        "application/octet-stream",
        cap,
        Some(chunk_ref),
        allow_local,
    )?;
    if (200..300).contains(&first.status) {
        return Ok(());
    }
    if matches!(first.status, 301 | 302 | 303 | 307 | 308) {
        let target = first
            .location
            .as_deref()
            .filter(|s| !s.is_empty())
            .context("下载跳转缺少目标地址")?;
        // Never forward the GitHub Bearer token to the CDN download host.
        chunk_ref = &mut on_chunk;
        let second = fetch(
            target,
            "",
            "application/octet-stream",
            cap,
            Some(chunk_ref),
            allow_local,
        )?;
        ensure!(
            (200..300).contains(&second.status),
            "下载安装包失败（HTTP {}）",
            second.status
        );
        return Ok(());
    }
    bail!("获取安装包下载地址失败（HTTP {}）", first.status);
}

fn fetch_expected_sha256(release: &Release, token: &str, allow_local: bool) -> Result<String> {
    let from_sums = if let Some(url) = &release.sums_url {
        let mut raw = Vec::new();
        fetch_asset_following_once(url, token, MAX_META_BYTES, allow_local, |chunk| {
            if raw.len().saturating_add(chunk.len()) > MAX_META_BYTES {
                return false;
            }
            raw.extend_from_slice(chunk);
            true
        })?;
        let text = String::from_utf8(raw).context("SHA256SUMS 编码无效")?;
        parse_sha256sums(&text, ASSET_NAME)
    } else {
        None
    };
    match (from_sums, release.asset_sha256.clone()) {
        (Some(a), Some(b)) => {
            ensure!(a == b, "SHA256SUMS 与 GitHub 附件摘要不一致，已中止更新");
            Ok(a)
        }
        (Some(a), None) => Ok(a),
        (None, Some(b)) => Ok(b),
        (None, None) => bail!("该 Release 缺少 SHA-256 校验和，拒绝自动安装"),
    }
}

pub fn current_app_bundle() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("无法确定当前应用路径")?;
    app_bundle_from_exe(&exe)
}

fn app_bundle_from_exe(exe: &Path) -> Result<PathBuf> {
    let text = exe.to_string_lossy();
    ensure!(
        !text.contains("/AppTranslocation/"),
        "应用正运行在 macOS 临时隔离目录中，请先拖入“应用程序”后再更新"
    );
    let macos = exe
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n == "MacOS"))
        .context("当前未从 MailGull.app 应用包启动，请手动前往 GitHub Release 下载")?;
    let contents = macos
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n == "Contents"))
        .context("当前未从 MailGull.app 应用包启动，请手动前往 GitHub Release 下载")?;
    let bundle = contents
        .parent()
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .context("当前未从 MailGull.app 应用包启动，请手动前往 GitHub Release 下载")?
        .to_path_buf();
    ensure!(
        bundle.join("Contents/Info.plist").is_file()
            && bundle.join("Contents/MacOS/MailGull").is_file(),
        "当前应用包结构不完整"
    );
    Ok(bundle)
}

fn check_no_symlinks(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let meta = fs::symlink_metadata(entry.path())?;
        ensure!(
            !meta.file_type().is_symlink(),
            "安装包内含未预期的符号链接，已中止更新"
        );
        if meta.is_dir() {
            check_no_symlinks(&entry.path())?;
        }
    }
    Ok(())
}

fn verify_bundle(app: &Path, expected_version: &str) -> Result<()> {
    let meta = fs::symlink_metadata(app).context("解压后的 MailGull.app 不存在")?;
    ensure!(
        meta.is_dir() && !meta.file_type().is_symlink(),
        "安装包中缺少有效的 MailGull.app"
    );
    check_no_symlinks(app)?;
    let plist = app.join("Contents/Info.plist");
    let exe = app.join("Contents/MacOS/MailGull");
    ensure!(
        plist.is_file() && exe.is_file(),
        "下载的应用包缺少 Info.plist 或主程序"
    );
    let out = Command::new("/usr/bin/plutil")
        .args(["-convert", "json", "-o", "-"])
        .arg(&plist)
        .output()
        .context("无法读取新版本 Info.plist")?;
    ensure!(out.status.success(), "新版本 Info.plist 格式无效");
    let info: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    ensure!(
        info["CFBundleIdentifier"].as_str() == Some(BUNDLE_ID),
        "应用标识符不匹配，已拒绝安装"
    );
    let found = info["CFBundleShortVersionString"].as_str().unwrap_or("");
    ensure!(
        Version::parse(found) == Version::parse(expected_version),
        "安装包版本（{found}）与发布标签（{expected_version}）不一致"
    );
    let sign = Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict", "--deep"])
        .arg(app)
        .output()
        .context("无法执行应用签名校验")?;
    ensure!(sign.status.success(), "新版本应用签名校验失败，已中止更新");
    let _ = Command::new("/usr/bin/xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(app)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(())
}

struct StageGuard(Option<PathBuf>);
impl StageGuard {
    fn keep(&mut self) -> PathBuf {
        self.0.take().unwrap()
    }
}
impl Drop for StageGuard {
    fn drop(&mut self) {
        if let Some(dir) = &self.0 {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

fn download_and_verify(
    release: &Release,
    token: &str,
    stage_parent: &Path,
    allow_local: bool,
    mut on_progress: impl FnMut(u64, u64) + Send,
) -> Result<(StageGuard, PathBuf)> {
    store::private_dir(stage_parent)?;
    let stage = stage_parent.join(format!("v-{}-{}", release.version, model::unique()));
    store::private_dir(&stage)?;
    let guard = StageGuard(Some(stage.clone()));

    let expected_sha = fetch_expected_sha256(release, token, allow_local)?;

    let archive = stage.join(ASSET_NAME);
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&archive)?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let total = release.asset_size;
    let mut write_error: Option<String> = None;

    fetch_asset_following_once(
        &release.asset_url,
        token,
        MAX_ARCHIVE_BYTES,
        allow_local,
        |chunk| {
            if let Err(e) = file.write_all(chunk) {
                write_error = Some(e.to_string());
                return false;
            }
            hasher.update(chunk);
            downloaded = downloaded.saturating_add(chunk.len() as u64);
            on_progress(downloaded, total);
            true
        },
    )?;
    if let Some(e) = write_error {
        bail!("写入更新包失败：{e}");
    }
    file.sync_all()?;
    drop(file);

    ensure!(downloaded > 0, "下载的安装包为空");
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    ensure!(
        digest == expected_sha,
        "安装包 SHA-256 校验失败，文件可能损坏或被篡改"
    );

    let unpacked = stage.join("unpacked");
    store::private_dir(&unpacked)?;
    let ditto = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(&archive)
        .arg(&unpacked)
        .output()
        .context("无法解压安装包")?;
    ensure!(ditto.status.success(), "解压更新安装包失败");

    let app = unpacked.join(APP_NAME);
    verify_bundle(&app, &release.version)?;
    Ok((guard, app))
}

fn spawn_swap_helper(
    wait_pid: u32,
    target_app: &Path,
    new_app: &Path,
    stage_dir: &Path,
    relaunch: bool,
) -> Result<std::process::Child> {
    let parent = target_app.parent().context("无法确定应用所在目录")?;
    let id = model::unique();
    let staged = parent.join(format!(".MailGull-update-{id}.app"));
    let backup = parent.join(format!(".MailGull-backup-{id}.app"));

    if fs::rename(new_app, &staged).is_err() {
        let status = Command::new("/usr/bin/ditto")
            .arg(new_app)
            .arg(&staged)
            .status()
            .context("无法将新版本写入应用目录")?;
        if !status.success() {
            let _ = fs::remove_dir_all(&staged);
            bail!(
                "无法写入 {}，请检查目录权限或将 MailGull 移至“应用程序”",
                parent.display()
            );
        }
    }

    let script = r#"
pid="$1"
target="$2"
staged="$3"
backup="$4"
work="$5"
relaunch="$6"
i=0
while [ "$i" -lt 150 ]; do
    kill -0 "$pid" 2>/dev/null || break
    /bin/sleep 0.1
    i=$((i + 1))
done
if /bin/mv "$target" "$backup"; then
    if /bin/mv "$staged" "$target"; then
        /bin/rm -rf "$backup" "$work"
        if [ "$relaunch" = "1" ]; then
            /usr/bin/open -n "$target"
        fi
        exit 0
    else
        /bin/mv "$backup" "$target" 2>/dev/null || true
        /bin/rm -rf "$staged" "$work"
        exit 1
    fi
else
    /bin/rm -rf "$staged" "$work"
    exit 1
fi
"#;
    let child = Command::new("/bin/sh")
        .args(["-c", script, "mailgull-updater"])
        .arg(wait_pid.to_string())
        .arg(target_app)
        .arg(&staged)
        .arg(&backup)
        .arg(stage_dir)
        .arg(if relaunch { "1" } else { "0" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match child {
        Ok(c) => Ok(c),
        Err(e) => {
            let _ = fs::remove_dir_all(&staged);
            Err(e.into())
        }
    }
}

/// Downloads, verifies, and stages the update beside the running `.app`, then
/// spawns a detached helper that waits for this process to exit, swaps the
/// bundle atomically, and relaunches MailGull. Caller should quit immediately
/// after `Ok(())`.
pub fn download_and_install(
    release: &Release,
    token: &str,
    on_progress: impl FnMut(u64, u64) + Send,
) -> Result<()> {
    let target = current_app_bundle()?;
    let updates_dir = store::base().join("updates");
    let (mut guard, new_app) =
        download_and_verify(release, token, &updates_dir, false, on_progress)?;
    let stage_dir = guard.keep();
    if let Err(e) = spawn_swap_helper(std::process::id(), &target, &new_app, &stage_dir, true) {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread,
    };

    #[test]
    fn semver_ordering() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("v0.1.1") > v("0.1.0"));
        assert!(v("v0.10.0") > v("v0.2.9"));
        assert!(v("1.0.0") > v("1.0.0-rc.1"));
        assert_eq!(v("v0.1.1"), v("0.1.1"));
        assert!(Version::parse("not-a-version").is_none());
        assert!(Version::parse("0.1.1-").is_none());
    }

    #[test]
    fn parse_sums_and_release_json() {
        let hex = "a".repeat(64);
        let sums = format!(
            "{hex}  MailGull-arm64.zip\n{}  MailGull-source.zip\n",
            "b".repeat(64)
        );
        assert_eq!(
            parse_sha256sums(&sums, ASSET_NAME).as_deref(),
            Some(hex.as_str())
        );
        assert!(parse_sha256sums("invalid line", ASSET_NAME).is_none());

        let json = serde_json::json!({
            "tag_name": "v0.1.1",
            "name": "MailGull v0.1.1",
            "body": "修复字体渲染并新增版本升级。",
            "html_url": "https://github.com/imal1/MailGull/releases/tag/v0.1.1",
            "published_at": "2026-12-28T01:00:00Z",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "MailGull-arm64.zip",
                    "size": 4000000,
                    "url": "https://api.github.com/repos/imal1/MailGull/releases/assets/1",
                    "digest": format!("sha256:{hex}")
                },
                {
                    "name": "SHA256SUMS",
                    "size": 128,
                    "url": "https://api.github.com/repos/imal1/MailGull/releases/assets/2"
                }
            ]
        });
        match parse_release(&json, "0.1.0").unwrap() {
            CheckResult::Available(rel) => {
                assert_eq!(rel.tag, "v0.1.1");
                assert_eq!(rel.version, "0.1.1");
                assert_eq!(rel.asset_sha256.as_deref(), Some(hex.as_str()));
                assert!(rel.sums_url.is_some());
            }
            other => panic!("expected available release, got {other:?}"),
        }
        assert!(matches!(
            parse_release(&json, "0.1.1").unwrap(),
            CheckResult::UpToDate { .. }
        ));
    }

    #[test]
    fn app_bundle_detection() {
        let tmp = std::env::temp_dir().join(format!("mg-upd-bundle-{}", model::unique()));
        let app = tmp.join("MailGull.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/Info.plist"), b"<plist/>").unwrap();
        let exe = app.join("Contents/MacOS/MailGull");
        fs::write(&exe, b"bin").unwrap();
        assert_eq!(app_bundle_from_exe(&exe).unwrap(), app);
        assert!(app_bundle_from_exe(Path::new("/tmp/target/release/mailgull")).is_err());
        assert!(
            app_bundle_from_exe(Path::new(
                "/private/var/folders/x/AppTranslocation/abc/d/MailGull.app/Contents/MacOS/MailGull"
            ))
            .is_err()
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    fn build_signed_dummy_app(dir: &Path, version: &str) -> PathBuf {
        let app = dir.join(APP_NAME);
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>
<key>CFBundleExecutable</key><string>MailGull</string>
<key>CFBundleShortVersionString</key><string>{version}</string>
<key>CFBundleVersion</key><string>2</string>
</dict></plist>"#
        );
        fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        let exe = app.join("Contents/MacOS/MailGull");
        fs::copy("/usr/bin/true", &exe).unwrap();
        let sign = Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-", "--timestamp=none"])
            .arg(&app)
            .status()
            .unwrap();
        assert!(sign.success(), "codesign dummy app failed");
        app
    }

    #[test]
    fn loopback_download_redirect_verify_and_atomic_swap() {
        let tmp = std::env::temp_dir().join(format!("mg-upd-e2e-{}", model::unique()));
        let build_dir = tmp.join("build");
        let install_dir = tmp.join("Applications");
        let stage_parent = tmp.join("stage");
        fs::create_dir_all(&build_dir).unwrap();
        fs::create_dir_all(&install_dir).unwrap();

        // Installed v0.1.0 bundle
        let target_app = build_signed_dummy_app(&install_dir, "0.1.0");
        // New v0.1.1 bundle zipped via ditto
        let new_src = build_signed_dummy_app(&build_dir, "0.1.1");
        let zip_path = tmp.join(ASSET_NAME);
        assert!(
            Command::new("/usr/bin/ditto")
                .args(["-c", "-k", "--keepParent", "--norsrc"])
                .arg(&new_src)
                .arg(&zip_path)
                .status()
                .unwrap()
                .success()
        );
        let zip_bytes = fs::read(&zip_path).unwrap();
        let zip_sha: String = Sha256::digest(&zip_bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let sums_bytes = format!("{zip_sha}  {ASSET_NAME}\n").into_bytes();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");
        let api_saw_token = Arc::new(AtomicBool::new(false));
        let cdn_leaked_token = Arc::new(AtomicBool::new(false));
        let api_saw = api_saw_token.clone();
        let cdn_leak = cdn_leaked_token.clone();
        let zip_clone = zip_bytes.clone();
        let sums_clone = sums_bytes.clone();
        let sha_clone = zip_sha.clone();
        let base_clone = base.clone();

        let server = thread::spawn(move || {
            // Expect 4 requests: /latest, /sums, /asset (302), /cdn-zip (200)
            for _ in 0..4 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                reader.read_line(&mut req_line).unwrap();
                let path = req_line.split_whitespace().nth(1).unwrap_or("");
                let mut has_auth = false;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if line.to_ascii_lowercase().starts_with("authorization:") {
                        has_auth = true;
                    }
                }
                match path {
                    "/latest" => {
                        if has_auth {
                            api_saw.store(true, Ordering::SeqCst);
                        }
                        let body = serde_json::json!({
                            "tag_name": "v0.1.1",
                            "name": "MailGull v0.1.1",
                            "body": "自动更新测试",
                            "html_url": "https://github.com/imal1/MailGull/releases/tag/v0.1.1",
                            "draft": false,
                            "prerelease": false,
                            "assets": [
                                {
                                    "name": ASSET_NAME,
                                    "size": zip_clone.len(),
                                    "url": format!("{base_clone}/asset"),
                                    "digest": format!("sha256:{sha_clone}")
                                },
                                {
                                    "name": SUMS_NAME,
                                    "size": sums_clone.len(),
                                    "url": format!("{base_clone}/sums")
                                }
                            ]
                        })
                        .to_string();
                        write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        )
                        .unwrap();
                    }
                    "/sums" => {
                        write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            sums_clone.len()
                        )
                        .unwrap();
                        stream.write_all(&sums_clone).unwrap();
                    }
                    "/asset" => {
                        write!(
                            stream,
                            "HTTP/1.1 302 Found\r\nLocation: {base_clone}/cdn-zip\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        )
                        .unwrap();
                    }
                    "/cdn-zip" => {
                        if has_auth {
                            cdn_leak.store(true, Ordering::SeqCst);
                        }
                        write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            zip_clone.len()
                        )
                        .unwrap();
                        stream.write_all(&zip_clone).unwrap();
                    }
                    other => panic!("unexpected path {other}"),
                }
            }
        });

        let release =
            match check_at(&format!("{base}/latest"), "0.1.0", "test-token", true).unwrap() {
                CheckResult::Available(r) => r,
                other => panic!("expected available, got {other:?}"),
            };
        let mut last_bytes = 0;
        let (mut guard, unpacked_app) =
            download_and_verify(&release, "test-token", &stage_parent, true, |done, _| {
                last_bytes = done;
            })
            .unwrap();
        assert_eq!(last_bytes, zip_bytes.len() as u64);
        assert!(
            api_saw_token.load(Ordering::SeqCst),
            "API must receive token"
        );
        assert!(
            !cdn_leaked_token.load(Ordering::SeqCst),
            "CDN redirect MUST NOT receive token"
        );

        // Spawn a short-lived dummy process so the swap helper genuinely waits for PID exit.
        let mut sleeper = Command::new("/bin/sleep").arg("0.2").spawn().unwrap();
        let stage_dir = guard.keep();
        let mut helper =
            spawn_swap_helper(sleeper.id(), &target_app, &unpacked_app, &stage_dir, false).unwrap();
        let _ = sleeper.wait();
        let status = helper.wait().unwrap();
        assert!(status.success(), "swap helper failed");
        server.join().unwrap();

        // Confirm installed bundle is now 0.1.1 and valid.
        verify_bundle(&target_app, "0.1.1").unwrap();
        assert!(!stage_dir.exists(), "stage dir should be cleaned up");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rejects_missing_or_mismatched_checksum() {
        let tmp = std::env::temp_dir().join(format!("mg-upd-bad-{}", model::unique()));
        let stage_parent = tmp.join("stage");
        let missing = Release {
            tag: "v0.1.1".into(),
            version: "0.1.1".into(),
            name: "v0.1.1".into(),
            notes: String::new(),
            html_url: RELEASES_PAGE.into(),
            published_at: String::new(),
            asset_url: "http://127.0.0.1:1/asset".into(),
            asset_size: 16,
            asset_sha256: None,
            sums_url: None,
        };
        assert!(download_and_verify(&missing, "", &stage_parent, true, |_, _| {}).is_err());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            let payload = b"corrupted zip bytes";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            )
            .unwrap();
            stream.write_all(payload).unwrap();
        });
        let mismatch = Release {
            asset_url: format!("http://{addr}/asset"),
            asset_sha256: Some("0".repeat(64)),
            ..missing
        };
        let err = download_and_verify(&mismatch, "", &stage_parent, true, |_, _| {})
            .err()
            .expect("mismatch must fail");
        assert!(err.to_string().contains("SHA-256"));
        server.join().unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }
    #[test]
    fn invalid_or_unreleased_metadata_cannot_start_installation() {
        use serde_json::json;
        assert!(Version::parse("1.0.0.1").is_none());
        assert!(Version::parse("1.0.0-alpha") < Version::parse("1.0.0-beta"));
        assert!(Version::parse("1.0.0-rc") < Version::parse("1.0.0"));
        assert!(parse_sha256sums(&"a".repeat(64), ASSET_NAME).is_none());
        let mut data = json!({"tag_name":"v2.0.0","assets":[]});
        for field in ["draft", "prerelease"] {
            data[field] = json!(true);
            assert!(
                parse_release(&data, "1.0.0")
                    .unwrap_err()
                    .to_string()
                    .contains("预发布")
            );
            data[field] = json!(false);
        }
        assert!(
            parse_release(&data, "1.0.0")
                .unwrap_err()
                .to_string()
                .contains(ASSET_NAME)
        );
        for size in [0, MAX_ARCHIVE_BYTES + 1] {
            data["assets"] = json!([{"name":ASSET_NAME,"url":"file:///invalid","size":size}]);
            assert!(parse_release(&data, "1.0.0").is_err());
        }
        // Invalid token bytes must be rejected before connecting to GitHub.
        assert!(check("invalid\nheader").is_err());
    }

    fn respond(replies: Vec<(u16, String)>) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/asset", listener.local_addr().unwrap());
        let redirect = url.clone();
        let server = thread::spawn(move || {
            for (status, body) in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(&stream);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                let location = if status == 302 {
                    format!("Location: {redirect}/target\r\n")
                } else {
                    String::new()
                };
                write!(stream,"HTTP/1.1 {status} Test\r\n{location}Connection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
            }
        });
        (url, server)
    }

    #[test]
    fn release_failures_and_redirect_errors_propagate_without_leaking_credentials() {
        for (code, token) in [
            (401, ""),
            (403, "sample"),
            (404, ""),
            (404, "sample"),
            (503, "sample"),
        ] {
            let (url, server) = respond(vec![(code, "error".into())]);
            let msg = check_at(&url, "1.0.0", token, true)
                .unwrap_err()
                .to_string();
            assert!(msg.contains(&code.to_string()) && !msg.contains("sample"));
            server.join().unwrap();
        }
        for codes in [vec![403], vec![302, 502]] {
            let (url, server) = respond(codes.into_iter().map(|n| (n, String::new())).collect());
            assert!(
                fetch_asset_following_once(&url, "sample", 256, true, |_| panic!("error body"))
                    .is_err()
            );
            server.join().unwrap();
        }
        let (url, server) = respond(vec![(200, "too long".into())]);
        assert!(fetch_asset_following_once(&url, "", 2, true, |_| true).is_err());
        server.join().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/unreachable", listener.local_addr().unwrap());
        drop(listener);
        assert!(
            check_at(&url, "1.0.0", "", true)
                .unwrap_err()
                .is::<native::TransportFailure>()
        );
    }

    #[test]
    fn checksums_must_agree_and_install_requires_an_application_bundle() {
        let digest = "c".repeat(64);
        let sums = format!("{digest} *{ASSET_NAME}");
        let (url, server) = respond(vec![(200, sums.clone()), (200, sums)]);
        let meta = serde_json::json!({"tag_name":"v2.0.0","assets":[
            {"name":ASSET_NAME,"url":"file:///invalid","size":42},{"name":SUMS_NAME,"url":url}]});
        let CheckResult::Available(mut release) = parse_release(&meta, "0.1.0").unwrap() else {
            unreachable!()
        };
        assert_eq!(fetch_expected_sha256(&release, "", true).unwrap(), digest);
        release.asset_sha256 = Some("b".repeat(64));
        assert!(fetch_expected_sha256(&release, "", true).is_err());
        server.join().unwrap();
        assert!(current_app_bundle().is_err());
        assert!(download_and_install(&release, "", |_, _| panic!("unexpected download")).is_err());
    }

    #[test]
    fn reject_incomplete_misidentified_tampered_or_linked_application_bundles() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("mg-upd-invalid-{}", model::unique()));
        store::private_dir(&dir)?;
        let _guard = StageGuard(Some(dir.clone()));
        let app = dir.join(APP_NAME);
        let exe = app.join("Contents/MacOS/MailGull");
        assert!(app_bundle_from_exe(&exe).is_err());
        fs::create_dir_all(&app)?;
        assert!(verify_bundle(&app, "1.0.0").is_err());
        let app = build_signed_dummy_app(&dir, "1.0.0");
        let link = dir.join("Alias.app");
        std::os::unix::fs::symlink(&app, &link)?;
        assert!(verify_bundle(&link, "1.0.0").is_err());
        assert!(
            verify_bundle(&app, "2.0.0")
                .unwrap_err()
                .to_string()
                .contains("版本")
        );
        let hidden = app.join("Contents/alias");
        std::os::unix::fs::symlink(&exe, &hidden)?;
        assert!(
            verify_bundle(&app, "1.0.0")
                .unwrap_err()
                .to_string()
                .contains("符号链接")
        );
        fs::remove_file(hidden)?;
        let plist = app.join("Contents/Info.plist");
        let original = fs::read_to_string(&plist)?;
        fs::write(&plist, original.replace(BUNDLE_ID, "test.invalid"))?;
        assert!(
            verify_bundle(&app, "1.0.0")
                .unwrap_err()
                .to_string()
                .contains("标识符")
        );
        fs::write(&plist, original)?;
        fs::write(&exe, b"not-signed")?;
        assert!(
            verify_bundle(&app, "1.0.0")
                .unwrap_err()
                .to_string()
                .contains("签名")
        );
        let absent = dir.join("missing.app");
        assert!(spawn_swap_helper(1, &app, &absent, &dir.join("unused"), false).is_err());
        assert!(app.exists());
        Ok(())
    }
}
