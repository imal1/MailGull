//! Narrow macOS bridges. UI methods must be called on the main thread.
//! Transport and Keychain calls are synchronous and belong on worker threads.
use anyhow::{Result, ensure};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    ffi::{CStr, CString, c_char, c_void},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs},
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    sync::{Condvar, Mutex, OnceLock, RwLock},
};
use url::Url;

type Receiver = unsafe extern "C" fn(*mut c_void, *const u8, usize, i32) -> bool;
type PanelDone = unsafe extern "C" fn(*mut c_void, *mut c_char);

#[repr(C)]
struct MgResource {
    bytes: *mut u8,
    len: usize,
    mime: *mut c_char,
}
type MgResourceHandler =
    unsafe extern "C" fn(*mut c_void, i64, *const c_char, bool, *mut MgResource) -> bool;
type MgActionCallback = unsafe extern "C" fn(*mut c_void, *const c_char, i64, *const c_char);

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
        accept: *const c_char,
        agent: *const c_char,
        receive: Receiver,
        context: *mut c_void,
        location: *mut *mut c_char,
        local: bool,
    ) -> i32;
    fn mg_fetch_image(
        url: *const c_char,
        receive: Receiver,
        context: *mut c_void,
        location: *mut *mut c_char,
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
    fn mg_chrome_create() -> *mut c_void;
    fn mg_chrome_update(view: *mut c_void, frames: *const f32, radius: f32, dark: bool, level: u8);
    fn mg_chrome_destroy(view: *mut c_void);
    fn mg_thread_create(
        res_fn: MgResourceHandler,
        res_ctx: *mut c_void,
        act_fn: MgActionCallback,
        act_ctx: *mut c_void,
    ) -> *mut c_void;
    fn mg_thread_layout(view: *mut c_void, offset: f32, pad: f32, top: f32, radius: f32);
    fn mg_thread_update(
        view: *mut c_void,
        payload_json: *const c_char,
        remote_token: *const c_char,
        msg_ids: *const i64,
        msg_count: usize,
    );
    fn mg_thread_destroy(view: *mut c_void);
    fn mg_quarantine(path: *const c_char) -> bool;
    fn mg_startup_error(s: *const c_char);
    fn mg_preview(path: *const c_char);
    fn mg_badge(count: i32);
    fn mg_menu_create(
        send: unsafe extern "C" fn(*mut c_void, i32),
        ctx: *mut c_void,
    ) -> *mut c_void;
    fn mg_menu_update(
        bar: *mut c_void,
        title: *const c_char,
        summary: *const c_char,
        syncing: bool,
        attention: bool,
    );
    fn mg_menu_destroy(bar: *mut c_void);
    fn mg_notify(title: *const c_char, body: *const c_char, identifier: *const c_char, wait: f64);
    fn mg_cancel_notification(identifier: *const c_char);
    fn mg_ical_time(value: *const c_char, zone: *const c_char) -> i64;
    fn mg_document(html: *const u8, len: usize) -> *mut c_char;
    fn mg_pdf(bytes: *const u8, n: usize) -> *mut c_char;
    #[cfg(feature = "ui-tests")]
    fn mg_trace(n: u64, start: bool);
    fn mg_fts(db: *mut rusqlite::ffi::sqlite3) -> i32;
}

/// Retained AppKit window background. Like the reader, it stays on the UI thread.
pub struct WindowChrome(NonNull<c_void>);
impl WindowChrome {
    pub fn new() -> Option<Self> {
        NonNull::new(unsafe { mg_chrome_create() }).map(Self)
    }
    pub fn view_ptr(&self) -> NonNull<c_void> {
        self.0
    }
    pub fn update(&self, frames: [[f32; 4]; 3], radius: f32, dark: bool, level: u8) {
        unsafe {
            mg_chrome_update(
                self.0.as_ptr(),
                frames.as_ptr().cast(),
                radius,
                dark,
                level.min(100),
            )
        }
    }
}
impl Drop for WindowChrome {
    fn drop(&mut self) {
        unsafe { mg_chrome_destroy(self.0.as_ptr()) }
    }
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

pub enum MenuAction {
    Open,
    Compose,
    Refresh,
    Outbox,
    Settings,
    Quit,
}

pub struct MenuBar {
    item: NonNull<c_void>,
    _sender: Box<async_channel::Sender<MenuAction>>,
}

impl MenuBar {
    pub fn create() -> Result<(Self, async_channel::Receiver<MenuAction>)> {
        unsafe extern "C" fn choose(ctx: *mut c_void, tag: i32) {
            let action = match tag {
                1 => MenuAction::Open,
                2 => MenuAction::Compose,
                3 => MenuAction::Refresh,
                4 => MenuAction::Outbox,
                5 => MenuAction::Settings,
                6 => MenuAction::Quit,
                _ => return,
            };
            // AppKit calls on the main thread. Drop disconnects it before freeing the sender.
            let sender = unsafe { &*ctx.cast::<async_channel::Sender<MenuAction>>() };
            let _ = sender.try_send(action);
        }
        let (tx, rx) = async_channel::unbounded();
        let mut sender = Box::new(tx);
        let item =
            NonNull::new(unsafe { mg_menu_create(choose, ptr::from_mut(sender.as_mut()).cast()) })
                .ok_or_else(|| anyhow::anyhow!("无法创建菜单栏图标，已保留程序坞图标"))?;
        Ok((
            Self {
                item,
                _sender: sender,
            },
            rx,
        ))
    }

    pub fn update(&self, title: &str, summary: &str, syncing: bool, attention: bool) {
        unsafe {
            mg_menu_update(
                self.item.as_ptr(),
                c(title).as_ptr(),
                c(summary).as_ptr(),
                syncing,
                attention,
            )
        }
    }
}

impl Drop for MenuBar {
    fn drop(&mut self) {
        unsafe { mg_menu_destroy(self.item.as_ptr()) }
    }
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
#[cfg(feature = "ui-tests")]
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
pub(crate) fn validate_github_url(url: &str, allow_local: bool) -> Result<(Url, bool)> {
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
        Some("api.github.com") if u.path().starts_with("/repos/imal1/MailGull/releases/") => {
            Ok((u, false))
        }
        Some("objects.githubusercontent.com" | "release-assets.githubusercontent.com") => {
            Ok((u, false))
        }
        _ => anyhow::bail!("不在允许的 GitHub Release 域名范围内"),
    }
}
pub fn fetch_github<'a>(
    url: &str,
    accept: &str,
    cap: usize,
    stream: Option<&'a mut Chunk<'a>>,
) -> Result<Fetch> {
    fetch_github_inner(url, accept, cap, stream, false)
}
#[cfg(test)]
pub(crate) fn fetch_github_local<'a>(
    url: &str,
    accept: &str,
    cap: usize,
    stream: Option<&'a mut Chunk<'a>>,
) -> Result<Fetch> {
    fetch_github_inner(url, accept, cap, stream, true)
}
fn fetch_github_inner<'a>(
    url: &str,
    accept: &str,
    cap: usize,
    stream: Option<&'a mut Chunk<'a>>,
    allow_local: bool,
) -> Result<Fetch> {
    ensure!(!accept.contains(['\r', '\n', '\0']), "无效的请求头");
    let (u, local) = validate_github_url(url, allow_local)?;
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
#[derive(Debug, Clone)]
pub struct WebAction {
    pub action: String,
    pub msg_id: i64,
    pub extra: String,
}

pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    let cgnat = o[0] == 100 && (64..=127).contains(&o[1]);
    let bench = o[0] == 198 && (o[1] == 18 || o[1] == 19);
    !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_broadcast()
        && !ip.is_documentation()
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && !cgnat
        && !bench
        && o[0] != 0
        && o[0] < 240
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let seg = ip.segments();
    let ula = (seg[0] & 0xfe00) == 0xfc00;
    let link_local = (seg[0] & 0xffc0) == 0xfe80;
    let doc = seg[0] == 0x2001 && seg[1] == 0x0db8;
    !ip.is_loopback() && !ip.is_unspecified() && !ip.is_multicast() && !ula && !link_local && !doc
}

pub fn validate_public_image_url(raw: &str) -> Result<Url> {
    let u = Url::parse(raw.trim())?;
    ensure!(
        matches!(u.scheme(), "https" | "http")
            && u.has_host()
            && u.username().is_empty()
            && u.password().is_none()
            && u.fragment().is_none()
            && u.as_str().len() <= 4096,
        "不允许的远程图片地址"
    );
    let host = u
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("远程图片缺少主机名"))?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    ensure!(
        !host.is_empty()
            && host != "localhost"
            && !host.ends_with(".localhost")
            && !host.ends_with(".local")
            && !host.ends_with(".internal")
            && !host.ends_with(".home.arpa"),
        "禁止访问本机或内网图片地址"
    );
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        ensure!(is_public_ip(ip), "禁止访问非公网 IP 图片地址");
        return Ok(u);
    }
    let port = u.port_or_known_default().unwrap_or(443);
    let mut resolved = (host.as_str(), port).to_socket_addrs()?;
    let mut saw_any = false;
    for addr in resolved.by_ref() {
        saw_any = true;
        ensure!(is_public_ip(addr.ip()), "域名解析到非公网地址");
    }
    ensure!(saw_any, "无法解析远程图片域名");
    Ok(u)
}

pub fn sniff_raster_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.len() >= 6 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.len() >= 2 && bytes.starts_with(b"BM") {
        return Some("image/bmp");
    }
    if bytes.len() >= 4 && bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return Some("image/x-icon");
    }
    if bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && matches!(&bytes[8..12], b"avif" | b"avis" | b"mif1")
    {
        return Some("image/avif");
    }
    None
}

const IMAGE_CACHE_BYTES: usize = 32 << 20;
const IMAGE_CACHE_ITEMS: usize = 256;
const IMAGE_MAX_SIZE: usize = 8 << 20;

#[derive(Default)]
struct CacheInner {
    map: HashMap<String, (Vec<u8>, &'static str)>,
    order: VecDeque<String>,
    total_bytes: usize,
    in_flight: HashSet<String>,
}

struct ImageCache {
    state: Mutex<CacheInner>,
    ready: Condvar,
}

impl ImageCache {
    fn new() -> Self {
        Self {
            state: Mutex::new(CacheInner::default()),
            ready: Condvar::new(),
        }
    }

    fn get_or_fetch(&self, raw_url: &str) -> Option<(Vec<u8>, &'static str)> {
        let mut guard = self.state.lock().ok()?;
        loop {
            if let Some(hit) = guard.map.get(raw_url) {
                return Some(hit.clone());
            }
            if !guard.in_flight.contains(raw_url) {
                guard.in_flight.insert(raw_url.to_owned());
                break;
            }
            guard = self.ready.wait(guard).ok()?;
        }
        drop(guard);

        let fetched = fetch_remote_image_uncached(raw_url);

        if let Ok(mut guard) = self.state.lock() {
            guard.in_flight.remove(raw_url);
            if let Some((ref bytes, mime)) = fetched
                && bytes.len() <= IMAGE_CACHE_BYTES / 4
            {
                if guard.map.contains_key(raw_url) {
                    guard.order.retain(|k| k != raw_url);
                } else {
                    guard.total_bytes = guard.total_bytes.saturating_add(bytes.len());
                }
                guard.map.insert(raw_url.to_owned(), (bytes.clone(), mime));
                guard.order.push_back(raw_url.to_owned());
                while (guard.total_bytes > IMAGE_CACHE_BYTES
                    || guard.order.len() > IMAGE_CACHE_ITEMS)
                    && let Some(oldest) = guard.order.pop_front()
                {
                    if let Some((old_bytes, _)) = guard.map.remove(&oldest) {
                        guard.total_bytes = guard.total_bytes.saturating_sub(old_bytes.len());
                    }
                }
            }
            self.ready.notify_all();
        }
        fetched
    }
}

fn fetch_remote_image_uncached(raw_url: &str) -> Option<(Vec<u8>, &'static str)> {
    let mut current = validate_public_image_url(raw_url).ok()?;
    for _ in 0..4 {
        let mut state = State {
            bytes: Vec::new(),
            received: 0,
            stream: None,
            failure: false,
            cap: IMAGE_MAX_SIZE,
        };
        let mut loc = ptr::null_mut();
        let status = unsafe {
            mg_fetch_image(
                c(current.as_str()).as_ptr(),
                sink,
                ptr::from_mut(&mut state).cast(),
                &mut loc,
            )
        };
        let location = unsafe { consume(loc) };
        if state.failure {
            return None;
        }
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let next_raw = location?;
            let resolved = current.join(&next_raw).ok()?;
            current = validate_public_image_url(resolved.as_str()).ok()?;
            continue;
        }
        if !(200..300).contains(&status) {
            return None;
        }
        let mime = sniff_raster_image(&state.bytes)?;
        return Some((state.bytes, mime));
    }
    None
}

fn cid_image_from_db(db_path: &Path, msg_id: i64, cid: &str) -> Option<(Vec<u8>, &'static str)> {
    use rusqlite::{Connection, OpenFlags};
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(800));
    let raw: String = conn
        .query_row("SELECT data FROM content WHERE id=?", [msg_id], |r| {
            r.get(0)
        })
        .ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let parts = parsed.get("parts")?.as_array()?;
    let slot = parts.iter().position(|p| {
        p.get("cid")
            .and_then(|v| v.as_str())
            .is_some_and(|v| v.eq_ignore_ascii_case(cid))
    })?;
    let bytes: Vec<u8> = conn
        .query_row(
            "SELECT bytes FROM attachment WHERE mail=? AND slot=?",
            rusqlite::params![msg_id, slot as i64],
            |r| r.get(0),
        )
        .ok()?;
    let mime = sniff_raster_image(&bytes)?;
    Some((bytes, mime))
}

struct ResourceContext {
    db_path: RwLock<PathBuf>,
    cache: ImageCache,
}

fn shared_resource_context() -> &'static ResourceContext {
    static CTX: OnceLock<ResourceContext> = OnceLock::new();
    CTX.get_or_init(|| ResourceContext {
        db_path: RwLock::new(PathBuf::new()),
        cache: ImageCache::new(),
    })
}

unsafe extern "C" fn handle_web_resource(
    _ctx: *mut c_void,
    msg_id: i64,
    key: *const c_char,
    remote: bool,
    out: *mut MgResource,
) -> bool {
    if key.is_null() || out.is_null() {
        return false;
    }
    let key = unsafe { CStr::from_ptr(key) }.to_string_lossy();
    let res = shared_resource_context();
    let found = if remote {
        res.cache.get_or_fetch(&key)
    } else {
        let path = res
            .db_path
            .read()
            .ok()
            .map(|p| p.clone())
            .unwrap_or_default();
        if path.as_os_str().is_empty() {
            None
        } else {
            cid_image_from_db(&path, msg_id, &key)
        }
    };
    let Some((bytes, mime)) = found else {
        return false;
    };
    if bytes.is_empty() {
        return false;
    }
    let buf = unsafe { libc::malloc(bytes.len()) }.cast::<u8>();
    if buf.is_null() {
        return false;
    }
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), buf, bytes.len());
    }
    let mime_c = c(mime);
    let mime_dup = unsafe { libc::strdup(mime_c.as_ptr()) };
    if mime_dup.is_null() {
        unsafe { libc::free(buf.cast()) };
        return false;
    }
    unsafe {
        (*out).bytes = buf;
        (*out).len = bytes.len();
        (*out).mime = mime_dup;
    }
    true
}

unsafe extern "C" fn handle_web_action(
    ctx: *mut c_void,
    action: *const c_char,
    msg_id: i64,
    extra: *const c_char,
) {
    if ctx.is_null() || action.is_null() {
        return;
    }
    let tx = unsafe { &*ctx.cast::<async_channel::Sender<WebAction>>() };
    let action = unsafe { CStr::from_ptr(action) }
        .to_string_lossy()
        .into_owned();
    let extra = if extra.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(extra) }
            .to_string_lossy()
            .into_owned()
    };
    let _ = tx.try_send(WebAction {
        action,
        msg_id,
        extra,
    });
}

pub struct ThreadWebView {
    view: NonNull<c_void>,
    act_ctx: *mut async_channel::Sender<WebAction>,
}

impl ThreadWebView {
    pub fn create(db_path: PathBuf) -> Result<(Self, async_channel::Receiver<WebAction>)> {
        if let Ok(mut guard) = shared_resource_context().db_path.write() {
            *guard = db_path;
        }
        let (tx, rx) = async_channel::unbounded();
        let act_ctx = Box::into_raw(Box::new(tx));
        let raw = unsafe {
            mg_thread_create(
                handle_web_resource,
                ptr::null_mut(),
                handle_web_action,
                act_ctx.cast(),
            )
        };
        let Some(view) = NonNull::new(raw) else {
            unsafe { drop(Box::from_raw(act_ctx)) };
            anyhow::bail!("无法创建内嵌邮件视图");
        };
        Ok((Self { view, act_ctx }, rx))
    }

    pub fn view_ptr(&self) -> NonNull<c_void> {
        self.view
    }

    pub fn set_db_path(&self, db_path: PathBuf) {
        if let Ok(mut guard) = shared_resource_context().db_path.write() {
            *guard = db_path;
        }
    }

    pub fn layout(&self, offset: f32, pad: f32, top: f32, radius: f32) {
        unsafe { mg_thread_layout(self.view.as_ptr(), offset, pad, top, radius) }
    }

    pub fn update(&self, payload_json: &str, remote_token: &str, msg_ids: &[i64]) {
        let json_c = c(payload_json);
        let tok_c = c(remote_token);
        unsafe {
            mg_thread_update(
                self.view.as_ptr(),
                json_c.as_ptr(),
                tok_c.as_ptr(),
                msg_ids.as_ptr(),
                msg_ids.len(),
            );
        }
    }
}

impl Drop for ThreadWebView {
    fn drop(&mut self) {
        unsafe {
            mg_thread_destroy(self.view.as_ptr());
            drop(Box::from_raw(self.act_ctx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn github_url_policy() {
        assert!(
            validate_github_url(
                "https://api.github.com/repos/imal1/MailGull/releases/latest",
                false
            )
            .is_ok()
        );
        assert!(
            validate_github_url(
                "https://release-assets.githubusercontent.com/file?sig=1",
                false
            )
            .is_ok()
        );
        assert!(
            validate_github_url(
                "https://api.github.com/repos/imal1/MailGull/releases/assets/1234",
                false
            )
            .is_ok()
        );
        for bad in [
            "https://api.github.com/repos/imal1/MailGull/releases-private/asset",
            "https://release-assets.githubusercontent.com:9000/file",
            "https://release-assets.githubusercontent.com/file#fragment",
            "https://api.github.com/repos/other/repo/releases/latest",
            "http://api.github.com/repos/imal1/MailGull/releases/latest",
            "https://evil.example/MailGull-arm64.zip",
            "https://user:pass@api.github.com/repos/imal1/MailGull/releases/latest",
            "http://127.0.0.1:8080/releases/latest",
        ] {
            assert!(validate_github_url(bad, false).is_err(), "{bad}");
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
    #[test]
    fn remote_image_ssrf_and_magic_sniffing() {
        for bad in [
            "http://127.0.0.1/a.png",
            "https://[::1]/a.png",
            "https://10.0.0.5/a.png",
            "https://172.16.1.2/a.png",
            "https://192.168.1.1/a.png",
            "https://169.254.169.254/latest/meta-data",
            "https://100.64.0.1/a.png",
            "https://[fe80::1]/a.png",
            "https://[fc00::1]/a.png",
            "https://[::ffff:127.0.0.1]/a.png",
            "https://localhost/a.png",
            "https://printer.local/a.png",
            "https://user:pass@1.1.1.1/a.png",
            "file:///etc/passwd",
        ] {
            assert!(validate_public_image_url(bad).is_err(), "{bad}");
        }
        assert!(validate_public_image_url("https://1.1.1.1/logo.png").is_ok());
        assert_eq!(
            sniff_raster_image(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]),
            Some("image/png")
        );
        assert_eq!(
            sniff_raster_image(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some("image/jpeg")
        );
        assert_eq!(sniff_raster_image(b"GIF89a"), Some("image/gif"));
        assert_eq!(sniff_raster_image(b"RIFF1234WEBP"), Some("image/webp"));
        assert_eq!(sniff_raster_image(b"BM12"), Some("image/bmp"));
        assert_eq!(sniff_raster_image(&[0, 0, 1, 0]), Some("image/x-icon"));
        assert_eq!(
            sniff_raster_image(b"\0\0\0\x18ftypavif"),
            Some("image/avif")
        );
        assert_eq!(sniff_raster_image(b"<svg><script/></svg>"), None);
        assert_eq!(sniff_raster_image(b"<html>bad</html>"), None);
        assert_eq!(sniff_raster_image(b""), None);
    }
}
