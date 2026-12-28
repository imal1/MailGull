//! Narrow macOS bridges. UI methods must be called on the main thread.
//! Transport and Keychain calls are synchronous and belong on worker threads.
use anyhow::{Result, ensure};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    path::{Path, PathBuf},
    ptr,
};
use url::Url;

type Receiver = unsafe extern "C" fn(*mut c_void, *const u8, usize, i32) -> bool;
type PanelDone = unsafe extern "C" fn(*mut c_void, *mut c_char);
unsafe extern "C" {
    fn mg_http(
        method: *const c_char,
        url: *const c_char,
        token: *const c_char,
        kind: *const c_char,
        body: *const u8,
        length: usize,
        receive: Receiver,
        context: *mut c_void,
        local: bool,
    ) -> i32;
    fn mg_fetch(
        url: *const c_char,
        token: *const c_char,
        accept: *const c_char,
        agent: *const c_char,
        receive: Receiver,
        context: *mut c_void,
        location: *mut *mut c_char,
        local: bool,
    ) -> i32;
    fn mg_secret(
        account: *const c_char,
        value: *const c_char,
        result: *mut *mut c_char,
        op: i32,
    ) -> i32;
    fn mg_pick(title: *const c_char, single: bool, ctx: *mut c_void, done: PanelDone);
    fn mg_save(name: *const c_char, ctx: *mut c_void, done: PanelDone);
    fn mg_open_url(url: *const c_char) -> bool;
    fn mg_html(title: *const c_char, html: *const c_char);
    fn mg_quarantine(path: *const c_char) -> bool;
    fn mg_startup_error(s: *const c_char);
    fn mg_preview(path: *const c_char);
    fn mg_badge(count: i32);
    fn mg_notify(title: *const c_char, body: *const c_char, identifier: *const c_char, wait: f64);
    fn mg_cancel_notification(identifier: *const c_char);
    fn mg_ical_time(value: *const c_char, zone: *const c_char) -> i64;
    fn mg_document(html: *const u8, len: usize) -> *mut c_char;
    fn mg_pdf(bytes: *const u8, n: usize) -> *mut c_char;
    fn mg_trace(n: u64, start: bool);
    fn mg_fts(db: *mut rusqlite::ffi::sqlite3) -> i32;
}
fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "�")).unwrap()
}
// All returned strings are strdup-owned, including the empty string.
unsafe fn consume(p: *mut c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let out = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    unsafe { libc::free(p.cast()) };
    Some(out)
}
async fn panel(open: impl FnOnce(*mut c_void, PanelDone)) -> Option<String> {
    // AppKit calls the completion once, even on cancel. It owns the sender
    // independently of the window, which may have closed before the reply.
    unsafe extern "C" fn finish(ctx: *mut c_void, value: *mut c_char) {
        let tx = unsafe { Box::from_raw(ctx.cast::<async_channel::Sender<Option<String>>>()) };
        let _ = tx.try_send(unsafe { consume(value) });
    }
    let (tx, rx) = async_channel::bounded::<Option<String>>(1);
    open(Box::into_raw(Box::new(tx)).cast(), finish);
    rx.recv().await.ok().flatten()
}
pub async fn pick(title: &str, single: bool) -> Vec<PathBuf> {
    panel(|ctx, done| unsafe { mg_pick(c(title).as_ptr(), single, ctx, done) })
        .await
        .and_then(|data| serde_json::from_str(&data).ok())
        .unwrap_or_default()
}
pub async fn save(name: String) -> Option<PathBuf> {
    panel(|ctx, done| unsafe { mg_save(c(&name).as_ptr(), ctx, done) })
        .await
        .map(PathBuf::from)
}
pub fn open_https(url: &str) -> Result<()> {
    let parsed = Url::parse(url)?;
    ensure!(
        parsed.scheme() == "https" && parsed.username().is_empty() && parsed.password().is_none(),
        "只允许安全的 HTTPS 链接"
    );
    ensure!(
        unsafe { mg_open_url(c(url).as_ptr()) },
        "系统浏览器无法打开链接"
    );
    Ok(())
}
pub fn html(title: &str, safe_body: &str) {
    unsafe { mg_html(c(title).as_ptr(), c(safe_body).as_ptr()) }
}
pub fn write_attachment(path: &Path, data: &[u8]) -> Result<()> {
    use std::{fs, io::Write, os::unix::fs::OpenOptionsExt};
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("附件路径无效"))?;
    let tmp = parent.join(format!(".mailgull-{}", crate::model::unique()));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        ensure!(
            unsafe { mg_quarantine(c(&tmp.to_string_lossy()).as_ptr()) },
            "此存储位置不支持 macOS 附件隔离，请换到本机目录"
        );
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
pub fn startup_error(reason: &str) {
    unsafe { mg_startup_error(c(reason).as_ptr()) }
}
pub fn preview(file: &Path) {
    unsafe { mg_preview(c(&file.to_string_lossy()).as_ptr()) }
}
pub fn badge(count: usize) {
    unsafe { mg_badge(count.min(i32::MAX as usize) as i32) }
}
pub fn ical_time(value: &str, zone: &str) -> Option<i64> {
    let ts = unsafe { mg_ical_time(c(value).as_ptr(), c(zone).as_ptr()) };
    (ts != i64::MIN).then_some(ts)
}
pub fn notify(title: &str, body: &str, id: &str, seconds: f64) {
    unsafe { mg_notify(c(title).as_ptr(), c(body).as_ptr(), c(id).as_ptr(), seconds) }
}
pub fn cancel_notification(id: &str) {
    unsafe { mg_cancel_notification(c(id).as_ptr()) }
}
pub(crate) fn register_fts(db: &rusqlite::Connection) -> Result<()> {
    // The pointer is borrowed only through the call. The function has no
    // captured Rust state, and SQLite owns the registration until close.
    let status = unsafe { mg_fts(db.handle()) };
    ensure!(status == 0, "SQLite FTS5 无法注册位置查询（{status}）");
    Ok(())
}
pub fn trace(number: u64, start: bool) {
    unsafe { mg_trace(number, start) }
}
pub fn document(html: &str) -> Option<String> {
    unsafe { consume(mg_document(html.as_ptr(), html.len())) }
}
pub fn pdf(bytes: &[u8]) -> Option<String> {
    unsafe { consume(mg_pdf(bytes.as_ptr(), bytes.len())) }
}

#[cfg(feature = "ui-tests")]
#[path = "../tests/qa/keyring.rs"]
mod keyring;
fn keychain(name: &str, value: &str, op: i32) -> Result<Option<String>> {
    #[cfg(feature = "ui-tests")]
    if std::env::args_os().any(|arg| arg == "--ui-test") {
        return keyring::isolated(name, value, op);
    }
    let mut p = ptr::null_mut();
    let code = unsafe { mg_secret(c(name).as_ptr(), c(value).as_ptr(), &mut p, op) };
    let out = unsafe { consume(p) };
    if code == -25300 && op != 1 {
        return Ok(None);
    }
    ensure!(code == 0, "无法访问 macOS 钥匙串 ({code})");
    Ok(out)
}
pub fn secret(key: &str) -> Result<Option<String>> {
    keychain(key, "", 0)
}
pub fn put_secret(key: &str, value: &str) -> Result<()> {
    keychain(key, value, 1)?;
    Ok(())
}
pub fn delete_secret(key: &str) -> Result<()> {
    keychain(key, "", 2)?;
    Ok(())
}

#[derive(Debug)]
pub struct TransportFailure(pub i32);
impl TransportFailure {
    /// Definitive pre-delivery failures in NSURLErrorDomain, never a timeout.
    pub fn offline(&self) -> bool {
        matches!(self.0, -1003 | -1004 | -1006 | -1009)
    }
}
impl std::fmt::Display for TransportFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.offline() {
            write!(f, "无法连接服务器（{}）", self.0)
        } else {
            write!(f, "连接失败或已取消（系统错误 {}）", self.0)
        }
    }
}
impl std::error::Error for TransportFailure {}
pub struct Response {
    pub status: i32,
    pub bytes: Vec<u8>,
}
impl Response {
    pub fn ok(self) -> Result<Self> {
        ensure!(
            (200..300).contains(&self.status),
            "服务器返回 HTTP {}",
            self.status
        );
        Ok(self)
    }
    pub fn json(self) -> Result<serde_json::Value> {
        let r = self.ok()?;
        if r.bytes.is_empty() {
            Ok(serde_json::Value::Null)
        } else {
            Ok(serde_json::from_slice(&r.bytes)?)
        }
    }
}
pub type Chunk<'a> = dyn FnMut(&[u8]) -> bool + Send + 'a;
struct State<'a> {
    bytes: Vec<u8>,
    received: usize,
    stream: Option<&'a mut Chunk<'a>>,
    failure: bool,
    cap: usize,
}
unsafe extern "C" fn sink(context: *mut c_void, ptr: *const u8, len: usize, status: i32) -> bool {
    // MGTransport serializes callbacks and waits for completion before returning.
    let state = unsafe { &mut *context.cast::<State<'_>>() };
    state.received = state.received.saturating_add(len);
    if len == 0 {
        return true;
    }
    if ptr.is_null() || state.received > state.cap {
        state.failure = true;
        return false;
    }
    let chunk = unsafe { std::slice::from_raw_parts(ptr, len) };
    if (200..300).contains(&status)
        && let Some(f) = &mut state.stream
    {
        return std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(chunk)))
            .unwrap_or(false);
    }
    state.bytes.extend_from_slice(chunk);
    true
}
pub fn validate_local(base: &str) -> Result<Url> {
    let u = Url::parse(base)?;
    ensure!(
        matches!(u.scheme(), "http" | "https")
            && matches!(u.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"))
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none(),
        "模型服务必须是本机地址，禁止代理到局域网或公网"
    );
    let mut parsed = u;
    if parsed.host_str() == Some("localhost") {
        parsed.set_host(Some("127.0.0.1"))?;
    }
    Ok(parsed)
}
pub fn request<'a>(
    method: &str,
    url: &str,
    key: &str,
    mime: &str,
    body: &[u8],
    stream: Option<&'a mut Chunk<'a>>,
) -> Result<Response> {
    ensure!(!key.contains(['\r', '\n', '\0']), "无效的认证信息");
    let mut u = Url::parse(url)?;
    let microsoft = u.host_str() == Some("login.microsoftonline.com")
        && method == "POST"
        && key.is_empty()
        && stream.is_none()
        && mime == "application/x-www-form-urlencoded"
        && u.query().is_none()
        && u.fragment().is_none()
        && u.path()
            .strip_prefix('/')
            .and_then(|p| p.strip_suffix("/oauth2/v2.0/token"))
            .is_some_and(crate::mail::tenant_valid);
    let local = !microsoft
        && !matches!(
            u.host_str(),
            Some("gmail.googleapis.com" | "oauth2.googleapis.com")
        );
    if local {
        u = validate_local(url)?;
    } else {
        ensure!(
            u.scheme() == "https"
                && u.username().is_empty()
                && u.password().is_none()
                && u.port().is_none(),
            "需要邮箱服务商的 HTTPS 接口"
        );
    }
    let mut state = State {
        bytes: Vec::new(),
        received: 0,
        stream,
        failure: false,
        cap: if local { 8 << 20 } else { 96 << 20 },
    };
    let status = unsafe {
        mg_http(
            c(method).as_ptr(),
            c(u.as_str()).as_ptr(),
            c(key).as_ptr(),
            c(mime).as_ptr(),
            body.as_ptr(),
            body.len(),
            sink,
            ptr::from_mut(&mut state).cast(),
            local,
        )
    };
    ensure!(!state.failure, "响应超过内存限制");
    if status <= 0 {
        return Err(TransportFailure(status).into());
    }
    Ok(Response {
        status,
        bytes: state.bytes,
    })
}
pub struct Fetch {
    pub status: i32,
    pub bytes: Vec<u8>,
    pub location: Option<String>,
}
pub(crate) fn validate_github_url(
    url: &str,
    token: &str,
    allow_local: bool,
) -> Result<(Url, bool)> {
    ensure!(!token.contains(['\r', '\n', '\0']), "无效的认证信息");
    let u = Url::parse(url)?;
    ensure!(
        u.username().is_empty() && u.password().is_none() && u.fragment().is_none(),
        "不允许包含凭据或片段的更新地址"
    );
    if allow_local && u.scheme() == "http" && matches!(u.host_str(), Some("127.0.0.1" | "[::1]")) {
        return Ok((u, true));
    }
    ensure!(
        u.scheme() == "https" && u.port().is_none(),
        "更新仅允许 HTTPS 官方地址"
    );
    match u.host_str() {
        Some("api.github.com") if u.path().starts_with("/repos/imal1/MailGull/releases") => {
            Ok((u, false))
        }
        Some("objects.githubusercontent.com" | "release-assets.githubusercontent.com") => {
            ensure!(token.is_empty(), "禁止向下载节点发送 GitHub 令牌");
            Ok((u, false))
        }
        _ => anyhow::bail!("不在允许的 GitHub Release 域名范围内"),
    }
}
pub fn fetch_github<'a>(
    url: &str,
    token: &str,
    accept: &str,
    cap: usize,
    stream: Option<&'a mut Chunk<'a>>,
) -> Result<Fetch> {
    fetch_github_inner(url, token, accept, cap, stream, false)
}
#[cfg(test)]
pub(crate) fn fetch_github_local<'a>(
    url: &str,
    token: &str,
    accept: &str,
    cap: usize,
    stream: Option<&'a mut Chunk<'a>>,
) -> Result<Fetch> {
    fetch_github_inner(url, token, accept, cap, stream, true)
}
fn fetch_github_inner<'a>(
    url: &str,
    token: &str,
    accept: &str,
    cap: usize,
    stream: Option<&'a mut Chunk<'a>>,
    allow_local: bool,
) -> Result<Fetch> {
    ensure!(!accept.contains(['\r', '\n', '\0']), "无效的请求头");
    let (u, local) = validate_github_url(url, token, allow_local)?;
    let agent = format!("MailGull/{}", env!("CARGO_PKG_VERSION"));
    let mut state = State {
        bytes: Vec::new(),
        received: 0,
        stream,
        failure: false,
        cap,
    };
    let mut loc = ptr::null_mut();
    let status = unsafe {
        mg_fetch(
            c(u.as_str()).as_ptr(),
            c(token).as_ptr(),
            c(accept).as_ptr(),
            c(&agent).as_ptr(),
            sink,
            ptr::from_mut(&mut state).cast(),
            &mut loc,
            local,
        )
    };
    let location = unsafe { consume(loc) };
    ensure!(!state.failure, "响应超过大小限制");
    if status <= 0 {
        return Err(TransportFailure(status).into());
    }
    Ok(Fetch {
        status,
        bytes: state.bytes,
        location,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn github_url_policy() {
        assert!(
            validate_github_url(
                "https://api.github.com/repos/imal1/MailGull/releases/latest",
                "dummy-token",
                false
            )
            .is_ok()
        );
        assert!(
            validate_github_url(
                "https://release-assets.githubusercontent.com/file?sig=1",
                "",
                false
            )
            .is_ok()
        );
        assert!(
            validate_github_url(
                "https://release-assets.githubusercontent.com/file?sig=1",
                "dummy-token",
                false
            )
            .is_err()
        );
        for bad in [
            "https://api.github.com/repos/other/repo/releases/latest",
            "http://api.github.com/repos/imal1/MailGull/releases/latest",
            "https://evil.example/MailGull-arm64.zip",
            "https://user:pass@api.github.com/repos/imal1/MailGull/releases/latest",
            "http://127.0.0.1:8080/releases/latest",
        ] {
            assert!(validate_github_url(bad, "", false).is_err(), "{bad}");
        }
    }
    #[test]
    fn local_endpoint_policy() {
        for bad in [
            "https://example.test",
            "http://127.0.0.1@evil.test",
            "http://user:password@localhost",
            "file:///tmp/foo",
            "http://10.0.0.2",
            "http://localhost?key=leak",
        ] {
            assert!(validate_local(bad).is_err(), "{bad}");
        }
        for good in [
            "http://[::1]:9999/v1",
            "http://localhost:8080/v1",
            "http://127.0.0.1:3425/v1",
        ] {
            assert!(validate_local(good).is_ok());
        }
    }
}
