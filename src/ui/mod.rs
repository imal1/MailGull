use crate::{
    editor::{Edited, Editor},
    icons::{filled_icon, icon},
    runtime::{
        self, Directory, Event, IconLocation, Jobs, LOCAL, Searcher, Sender, SyncState, Workers,
    },
};
use anyhow::{Context as _, Result, bail, ensure};
use gpui::{prelude::*, *};
use mailgull::{
    ai::{self, Task as Assist},
    gmail, mail, markup, mime,
    model::bits::*,
    model::*,
    native, oauth, outbox, query,
    search::{Page, Sort},
    store::{Store, account_path},
    update,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use style::*;
mod account;
mod actions;
#[cfg(feature = "ui-tests")]
#[path = "../../tests/qa/bench.rs"]
pub(crate) mod bench;
mod compose;
mod layout;
mod menu_bar;
mod overlay;
mod panels;
#[cfg(feature = "ui-tests")]
#[path = "../../tests/qa/gui.rs"]
pub(crate) mod qa;
mod reader;
mod style;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Mail,
    Drafts,
    Queue,
    InboxAI,
    Settings,
    Subscriptions,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Preference {
    Appearance,
    Accounts,
    Compose,
    Model,
    Filters,
    Updates,
    Vacation,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Popup {
    Accounts,
    Server,
    Smart,
    RuleMatch,
    Advanced,
    LabelEdit,
    RemoveLabel,
    RemoveRule,
    DiscardDraft,
    ApplyLabel,
    MoveFolder,
    KeepLocal(i64),
    More,
    Selection,
    Writing,
    Stars,
    Schedule,
    Snooze,
    RowSnooze(i64),
    Rule,
    Disconnect,
    Help,
    Unsubscribe,
}
#[derive(Clone)]
enum Act {
    Collapse,
    Nav(String),
    Tab(usize),
    Screen(Screen),
    Preference(Preference),
    IconLocation(IconLocation),
    Toggle(Popup),
    Close,
    Search,
    Clear,
    ChooseQuery(String),
    SmartQuery(Option<&'static str>),
    ApplyLabels,
    Advanced,
    RuleFromForm,
    ResetAdvanced,
    SelectPage,
    SelectMatching(Option<(u64, bool)>),
    Chip(String),
    RemoveChip(usize),
    Sort,
    Page(bool),
    Refresh,
    ToggleAll,
    Select(i64),
    Star(i64, u8),
    Open(i64),
    OpenHint(i64),
    OpenMsg(i64),
    Back,
    Mark(String),
    RowAction(i64, Box<Act>),
    Label(String),
    MoveTo(String),
    KeepLocal(i64),
    SaveLabel,
    EditLabel(String),
    LabelColor(String),
    DeleteLabel,
    ConfirmRemoveRule(String),
    Switch(String),
    Login,
    Server(account::Action),
    Disconnect,
    Import,
    ImportFiles(Vec<PathBuf>),
    AddFiles(Vec<PathBuf>),
    Rebuild,
    ToggleMore,
    Compose,
    Reply(bool, bool),
    ReplyMessage(i64, bool, bool),
    Details(i64),
    OpenDraft(String),
    ConfirmDiscard(String),
    EditGmail(i64),
    SyncDraft,
    UnlinkDraft,
    SaveDraft,
    Discard,
    Send(bool),
    UndoSend(i64),
    Verify(i64),
    Retry(i64),
    Format(&'static str),
    Attach,
    Detach(usize),
    PreviewFile(usize),
    PreviewDraft,
    Contact(&'static str, String),
    SetSchedule(i64),
    Snooze(i64),
    ReadHtml(i64),
    TogglePlain(i64),
    RemoteImages(i64, bool),
    TrustSender(String),
    CopyBody(i64),
    ToggleMsg(i64),
    Quote(i64),
    File(i64, usize, bool),
    ToggleSplit,
    ShowStars(i64),
    SaveConfig,
    ForgetKey,
    ToggleSetting(&'static str),
    Models,
    PickModel(String),
    SaveRule,
    RuleAction(String, bool),
    RemoveRule(String),
    Vacation,
    Ask(Assist),
    AskMessage(Assist, i64),
    ToggleTranslation,
    PickReply(usize),
    StopAi,
    UseAi,
    HideAi,
    Done(i64),
    AiSource(i64),
    ManageSubscription(i64),
    Unsubscribe(bool),
    AmpSlide(bool),
    AmpToggle(usize),
    AmpSelect(usize),
    AmpCheck,
    AmpPanel(usize),
    Reminder(String, i64),
    ClearHistory,
    MoreFiles,
    Copy(String),
    Minimize,
    ResizeDraft,
    CopyAi,
    Restore,
    PreviewCard(String),
    AcceptCard(usize),
    CheckUpdate,
    InstallUpdate,
    OpenRelease,
}
#[derive(Default)]
struct UpdateState {
    checking: bool,
    installing: bool,
    downloaded: u64,
    total: u64,
    available: Option<update::Release>,
    latest: String,
    note: String,
    error: bool,
}
#[derive(Default)]
struct Answer {
    cards: Vec<mailgull::cards::Card>,
    citations: Vec<usize>,
    action: Option<Assist>,
    question: String,
    hidden: bool,
    replies: Vec<String>,
    completion_at: usize,
    loading: bool,
    output: String,
    sources: Vec<i64>,
    items: Vec<ai::InboxItem>,
    error: bool,
}
#[derive(Default)]
struct Reader {
    tid: i64,
    messages: Vec<Message>,
    expanded: BTreeSet<i64>,
    quotes: BTreeSet<i64>,
    details: BTreeSet<i64>,
    plain_mode: BTreeSet<i64>,
    allow_remote: BTreeSet<i64>,
    block_remote: BTreeSet<i64>,
    amp: markup::Amp,
    panels: BTreeSet<usize>,
}
struct WebThread {
    host: native::ThreadWebView,
    view: NativeView,
    remote_token: String,
    last_digest: u64,
    gutter: f32,
    dark: bool,
}
struct Banner {
    message: String,
    bad: bool,
    undo: Option<i64>,
}
pub struct Mailbox {
    #[cfg(feature = "ui-tests")]
    signal: Option<async_channel::Sender<()>>,
    directory: Directory,
    menu_bar: Option<native::MenuBar>,
    db: Store,
    settings: Settings,
    searcher: Searcher,
    tx: Sender,
    workers: Workers,
    root: FocusHandle,
    editors: BTreeMap<String, Entity<Editor>>,
    screen: Screen,
    preference: Preference,
    system_dark: bool,
    popup: Option<Popup>,
    menu_anchor: Bounds<Pixels>,
    file_panel_open: bool,
    server: account::Form,
    collapsed: bool,
    more: bool,
    folders: Vec<(String, String)>,
    destinations: Vec<(String, String)>,
    folder_colors: BTreeMap<String, u32>,
    folder_names: BTreeSet<String>,
    edit_label: Option<String>,
    label_color: String,
    apply_label: bool,
    removing_rule: String,
    discarding_draft: String,
    folder: String,
    category: usize,
    query: String,
    sort: Sort,
    page: Page,
    sender_hues: BTreeMap<String, usize>,
    selection: BTreeSet<i64>,
    cursor: usize,
    keyboard_cursor: bool,
    open_after: Option<(u64, bool)>,
    hint_idx: Option<usize>,
    searching: bool,
    hints: bool,
    unread: usize,
    counts: [usize; 5],
    generation: u64,
    finish: Option<(u64, Instant)>,
    reader: Reader,
    web: Option<WebThread>,
    web_db_path: PathBuf,
    chrome: Option<(NativeView, native::WindowChrome)>,
    layout: layout::Metrics,
    star_target: i64,
    draft: Option<Draft>,
    drafts: Vec<Draft>,
    minimized: bool,
    expanded_draft: bool,
    queue: Vec<outbox::Pending>,
    sync_issues: Vec<outbox::Pending>,
    uploading: Option<String>,
    dirty: bool,
    save_serial: u64,
    undo_seconds: u32,
    models: Vec<String>,
    ai: Answer,
    ai_serial: Arc<AtomicU64>,
    done: BTreeSet<i64>,
    status: String,
    banner: Option<Banner>,
    banner_serial: u64,
    focus_after: Option<String>,
    #[cfg(feature = "ui-tests")]
    perf: Option<bench::Perf>,
    narrow: bool,
    scroll: UniformListScrollHandle,
    show_cc: bool,
    show_files: bool,
    local_confirm: bool,
    away_form: Vacation,
    subscriptions: Vec<mailgull::store::Subscription>,
    unsubscribe: Option<mime::Unsubscribe>,
    label_changes: Delta,
    filter_changes: Delta,
    include_attachment: bool,
    include_hidden: bool,
    advanced_more: bool,
    model_more: bool,
    smaller: bool,
    update: UpdateState,
}
const FILTERS: [&str; 5] = ["primary", "social", "promotions", "updates", "forums"];
const EDITORS: [(&str, &str); 29] = [
    ("q", "搜索邮件"),
    ("to", ""),
    ("cc", ""),
    ("bcc", ""),
    ("subject", ""),
    ("body", "撰写邮件"),
    ("from", "姓名或邮箱"),
    ("recipient", "姓名或邮箱"),
    ("contains", "支持 OR、引号及搜索运算符"),
    ("exclude", ""),
    ("title", ""),
    ("after", "YYYY/MM/DD"),
    ("before", "YYYY/MM/DD"),
    ("file", "附件名称或扩展名"),
    ("size", "如 500K、2M"),
    ("label", "例如 工作/评审"),
    ("date", "YYYY-MM-DD HH:MM"),
    ("ask", "例如 最近一周有附件的未读邮件"),
    ("identity", "例如 me@example.com，多个地址用逗号分隔"),
    ("signature", "写信时自动添加"),
    ("endpoint", "http://127.0.0.1:3425/v1"),
    ("model", "本机模型名称"),
    ("key", "留空以保留已存密钥"),
    ("translation", "简体中文"),
    ("vac_start", "留空即刻生效，YYYY-MM-DD HH:MM"),
    ("vac_end", "留空不设结束时间，YYYY-MM-DD HH:MM"),
    ("vacation", "自动回复正文"),
    ("vacation_title", "自动回复主题"),
    ("rule", "搜索条件，例如 from:ann@example.com"),
];
pub(crate) struct Startup {
    dir: Directory,
    db: Store,
    db_path: PathBuf,
    settings: Settings,
    #[cfg(feature = "ui-tests")]
    perf: bool,
    auto_update: bool,
}
impl Startup {
    pub(crate) fn menu_only(&self) -> bool {
        self.dir.icons == IconLocation::MenuBar
    }

    pub fn load() -> Result<Self> {
        let dir = Directory::load().context("无法读取账号目录，原文件已保留")?;
        Self::open(dir, true)
    }

    fn open(dir: Directory, auto_update: bool) -> Result<Self> {
        let name = &dir.active;
        let db_path = account_path(name);
        let db = runtime::open_account(name).context("无法打开本地邮箱")?;
        let settings = db.settings().context("无法读取账号设置")?;
        ensure!(settings.account == *name, "账号与本地缓存不匹配");
        Ok(Self {
            dir,
            db,
            db_path,
            settings,
            #[cfg(feature = "ui-tests")]
            perf: false,
            auto_update,
        })
    }
}
impl Mailbox {
    fn after_paint(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "ui-tests")]
        if self.signal.is_some() && self.perf.is_some() {
            return;
        }
        let Some((generation, _start)) = self.finish.take() else {
            return;
        };
        let view = cx.weak_entity();
        w.on_next_frame(move |_, cx| {
            #[cfg(feature = "ui-tests")]
            let elapsed = _start.elapsed().as_secs_f64() * 1000.;
            #[cfg(feature = "ui-tests")]
            native::trace(generation, false);
            let _ = view.update(cx, |app, cx| {
                if app.generation != generation {
                    return;
                }
                if app.ai.action == Some(Assist::Interpret) && !app.ai.loading {
                    if let Err(e) = app.ask(Assist::Overview, cx) {
                        app.ai.output = e.to_string();
                        app.ai.error = true;
                    }
                    cx.notify();
                }
                #[cfg(feature = "ui-tests")]
                bench::record(app, elapsed, cx);
            });
        });
    }
    pub fn new(window: &mut Window, cx: &mut Context<Self>, startup: Startup) -> Self {
        let Startup {
            dir,
            db,
            db_path,
            settings,
            #[cfg(feature = "ui-tests")]
            perf,
            auto_update,
        } = startup;
        let name = dir.active.clone();
        let (tx, rx) = async_channel::unbounded::<(String, Event)>();
        let root = cx.focus_handle();
        root.focus(window, cx);
        let chrome = native::WindowChrome::new().and_then(|host| {
            // The bridge creates an unattached, retained NSView on the main thread.
            let view = unsafe { NativeView::new(host.view_ptr(), window, cx) }.ok()?;
            // Offscreen frames use solid colors. Repaint when AppKit can
            // composite the material again, even if no mail has changed.
            window
                .observe_window_visibility(|state, w, _| {
                    if state.is_visible() {
                        w.refresh();
                    }
                })
                .detach();
            Some((view, host))
        });
        let mut workers = BTreeMap::new();
        #[cfg(not(feature = "ui-tests"))]
        let perf = false;
        if !perf {
            for id in &dir.accounts {
                #[cfg(feature = "ui-tests")]
                if id == qa::ACCOUNT {
                    continue;
                }
                workers.insert(id.clone(), Jobs::start(id.clone(), tx.clone()));
            }
        }
        let mut this = Self {
            #[cfg(feature = "ui-tests")]
            signal: None,
            directory: dir,
            menu_bar: None,
            db,
            root,
            searcher: Searcher::new(db_path.clone(), name, tx.clone()),
            workers,
            tx,
            editors: BTreeMap::new(),
            screen: Screen::Mail,
            preference: Preference::Appearance,
            system_dark: matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            popup: None,
            menu_anchor: Bounds::default(),
            file_panel_open: false,
            server: account::Form::default(),
            collapsed: false,
            more: false,
            folders: vec![],
            destinations: Vec::new(),
            folder_colors: BTreeMap::new(),
            folder_names: BTreeSet::new(),
            edit_label: None,
            label_color: String::new(),
            apply_label: false,
            removing_rule: String::new(),
            discarding_draft: String::new(),
            folder: "in:inbox".into(),
            category: 0,
            query: String::new(),
            sort: Sort::Recent,
            page: Page::default(),
            sender_hues: BTreeMap::new(),
            selection: BTreeSet::new(),
            cursor: 0,
            keyboard_cursor: false,
            open_after: None,
            hint_idx: None,
            searching: false,
            hints: false,
            unread: 0,
            counts: [0; 5],
            generation: 0,
            finish: None,
            reader: Reader::default(),
            web: None,
            web_db_path: db_path.clone(),
            chrome,
            layout: layout::Metrics::for_window(window, false),
            star_target: 0,
            draft: None,
            drafts: vec![],
            minimized: false,
            expanded_draft: false,
            queue: vec![],
            sync_issues: vec![],
            uploading: None,
            dirty: false,
            save_serial: 0,
            undo_seconds: settings.undo,
            models: vec![],
            ai: Answer::default(),
            ai_serial: Arc::new(AtomicU64::new(0)),
            done: BTreeSet::new(),
            status: String::new(),
            banner: None,
            banner_serial: 0,
            focus_after: None,
            #[cfg(feature = "ui-tests")]
            perf: perf.then(bench::Perf::new),
            narrow: false,
            scroll: UniformListScrollHandle::new(),
            show_cc: false,
            show_files: false,
            local_confirm: settings.model_local_confirmed,
            away_form: settings.vacation.clone(),
            subscriptions: vec![],
            unsubscribe: None,
            label_changes: Delta::default(),
            filter_changes: Delta::default(),
            include_attachment: false,
            include_hidden: false,
            advanced_more: false,
            model_more: false,
            smaller: false,
            update: UpdateState::default(),
            settings,
        };
        for (key, label) in EDITORS {
            this.add_editor(key, label, cx);
        }
        this.settings_to_fields(cx);
        let q = this.editors["q"].read(cx).focus.clone();
        cx.on_focus(&q, window, |app, _, cx| {
            app.hints = true;
            app.hint_idx = None;
            cx.notify();
        })
        .detach();
        cx.on_blur(&q, window, |app, _, cx| {
            app.hints = false;
            cx.notify();
        })
        .detach();
        cx.observe_window_appearance(window, |app, window, cx| {
            app.sync_system_appearance(window, cx);
        })
        .detach();
        cx.on_app_quit(|app, cx| {
            if app.dirty
                && let Err(e) = app.persist_draft(cx)
            {
                eprintln!("关闭时保存草稿失败 {e}");
            }
            async {}
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            // Pre-warm the single persistent WKWebView right after the first
            // frame so the WebContent process is already hot before the first click.
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                #[cfg(feature = "ui-tests")]
                if app.perf.is_some() {
                    return;
                }
                app.ensure_web(window, cx);
            });
        })
        .detach();
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            view.update(cx, |app, cx| {
                if !app.can_close(cx) {
                    return false;
                }
                if app.menu_bar.is_some() {
                    cx.hide();
                    return false;
                }
                true
            })
            .unwrap_or(true)
        });
        if let Err(e) = this.refresh_lists() {
            this.status = e.to_string();
        }
        this.submit(0);
        if auto_update && !this.settings.disable_auto_update {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let _ = this.update(cx, |app, cx| app.start_update_check(false, cx));
            })
            .detach();
        }
        cx.spawn(async move |this, cx| {
            while let Ok((account, event)) = rx.recv().await {
                if this
                    .update(cx, |app, cx| app.receive(account, event, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        this
    }
    fn add_editor(&mut self, key: &str, label: &str, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let mut e = Editor::new(
                label,
                matches!(key, "body" | "signature" | "vacation"),
                matches!(key, "key" | "mx_password" | "mx_smtp_password"),
                cx,
            );
            e.dark = self.dark();
            e
        });
        let k = key.to_owned();
        cx.subscribe(&input, move |app, _, _: &Edited, cx| app.edited(&k, cx))
            .detach();
        self.editors.insert(key.to_string(), input);
    }
    fn edited(&mut self, name: &str, cx: &mut Context<Self>) {
        mailgull::store::foreground_activity();
        match name {
            k if k.starts_with("mx_") => self.account_edited(k, cx),
            "q" => {
                self.stop_ai(cx);
                self.query = self.get("q", cx);
                self.selection.clear();
                self.screen = Screen::Mail;
                self.hint_idx = None;
                self.keyboard_cursor = false;
                self.scroll = UniformListScrollHandle::new();
                self.cursor = 0;
                self.reader = Reader::default();
                self.popup = None;
                self.hints = true;
                self.submit(0);
            }
            "to" | "cc" | "bcc" | "body" | "subject" if self.draft.is_some() => {
                if name == "body" && self.ai.action.is_some_and(Assist::edits) {
                    self.stop_ai(cx);
                }
                self.dirty = true;
                self.save_serial += 1;
                let serial = self.save_serial;
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(350))
                        .await;
                    let _ = this.update(cx, |app, cx| {
                        if app.save_serial == serial && app.dirty {
                            if let Err(e) = app.persist_draft(cx) {
                                app.toast(&e.to_string(), true, None, cx);
                            }
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            "endpoint" | "model" => {
                self.local_confirm = false;
            }
            _ => {}
        }
        cx.notify();
    }
    fn get(&self, key: &str, cx: &App) -> String {
        self.editors
            .get(key)
            .map(|e| e.read(cx).value.clone())
            .unwrap_or_default()
    }
    fn set(&self, key: &str, value: impl Into<String>, cx: &mut Context<Self>) {
        if let Some(e) = self.editors.get(key) {
            e.update(cx, |e, cx| e.set(value, cx));
        }
    }
    fn settings_to_fields(&mut self, cx: &mut Context<Self>) {
        let s = &self.settings;
        self.local_confirm = s.model_local_confirmed;
        self.away_form = s.vacation.clone();
        for (name, val) in [
            ("identity", &s.aliases.join(", ")),
            ("signature", &s.signature),
            ("endpoint", &s.model_url),
            ("model", &s.model),
            ("translation", &s.translation),
            ("vacation", &s.vacation.body()),
            ("vacation_title", &s.vacation.response_subject),
            ("vac_start", &Vacation::show_time(&s.vacation.start_time)),
            ("vac_end", &Vacation::show_time(&s.vacation.end_time)),
        ] {
            self.set(name, val, cx);
        }
        self.set("key", "", cx);
        self.sync_editor_theme(cx);
    }
    pub(super) fn dark(&self) -> bool {
        if self.settings.auto_dark {
            self.system_dark
        } else {
            self.settings.dark
        }
    }
    pub(super) fn sync_editor_theme(&self, cx: &mut Context<Self>) {
        let dark = self.dark();
        for e in self.editors.values() {
            e.update(cx, |editor, cx| {
                editor.dark = dark;
                cx.notify();
            });
        }
    }
    fn sync_system_appearance(&mut self, window: &Window, cx: &mut Context<Self>) {
        let system_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        if self.system_dark != system_dark {
            self.system_dark = system_dark;
            if self.settings.auto_dark {
                self.sync_editor_theme(cx);
                cx.notify();
            }
        }
    }
    fn focus(&mut self, name: &str) {
        self.focus_after = Some(name.to_string());
    }
    fn account(&self) -> &str {
        &self.directory.active
    }
    fn remote(&self) -> bool {
        #[cfg(feature = "ui-tests")]
        if self.account() == qa::ACCOUNT {
            return false;
        }
        self.account() != LOCAL
    }
    fn gmail(&self) -> bool {
        self.remote() && self.settings.mail.is_none()
    }
    fn remote_flags(&self) -> bool {
        self.remote()
            && self
                .settings
                .mail
                .as_ref()
                .is_none_or(|s| s.receive == mail::Receive::Imap)
    }
    fn palette(&self) -> Palette {
        Palette::new(self.dark())
    }
    fn reading(&self) -> bool {
        self.reader.tid != 0
    }
    fn query_string(&self) -> String {
        if !self.query.trim().is_empty() {
            self.query.clone()
        } else if self.folder == "in:inbox" {
            format!("in:inbox category:{}", FILTERS[self.category])
        } else {
            self.folder.clone()
        }
    }
    fn submit(&mut self, offset: usize) {
        self.searching = true;
        self.generation = self.searcher.submit(self.query_string(), self.sort, offset);
    }
    fn refresh_labels(&mut self) -> Result<()> {
        let mut stmt = self
            .db
            .conn
            .prepare_cached("SELECT uid,name,color FROM label_defs ORDER BY name COLLATE NOCASE")?;
        let mut rows = stmt.query([])?;
        let mut colors = BTreeMap::new();
        let mut names = BTreeSet::new();
        let mut folders = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let title: String = row.get(1)?;
            if let Ok(color) =
                u32::from_str_radix(row.get_ref(2)?.as_str()?.trim_start_matches('#'), 16)
            {
                colors.insert(id.clone(), color);
            }
            names.insert(title.clone());
            folders.push((id, title));
        }
        self.destinations = mail::destinations(&self.db, &self.settings)?;
        self.folders = folders;
        self.folder_names = names;
        self.folder_colors = colors;
        Ok(())
    }
    fn refresh_lists(&mut self) -> Result<()> {
        if self.screen == Screen::Subscriptions {
            self.subscriptions = self.db.subscriptions()?;
        }
        self.refresh_labels()?;
        if self.folder.starts_with("label:\"")
            && !self
                .folders
                .iter()
                .any(|(id, _)| self.folder == format!("label:\"{id}\""))
        {
            self.folder = "in:inbox".into();
        }
        self.drafts = self.db.drafts()?;
        self.queue = outbox::list(&self.db)?;
        self.sync_issues = outbox::sync_issues(&self.db)?;
        self.done = self
            .db
            .ids("SELECT CAST(item AS INTEGER) FROM ai_done", [])?
            .into_iter()
            .collect();
        let numbers = self.db.conn.query_row(
            "SELECT count(*),count(*) FILTER(WHERE (flags & ?1)=0 OR (flags & ?2)!=0),
            count(*) FILTER(WHERE (flags & ?3)!=0),count(*) FILTER(WHERE (flags & ?4)!=0),
            count(*) FILTER(WHERE (flags & ?5)!=0),count(*) FILTER(WHERE (flags & ?6)!=0)
            FROM mail WHERE (flags & ?7)=?8",
            rusqlite::params![
                CATEGORIES,
                PERSONAL,
                SOCIAL,
                PROMO,
                UPDATES,
                FORUMS,
                INBOX | UNREAD | HIDDEN,
                INBOX | UNREAD
            ],
            |r| {
                Ok((
                    r.get::<_, usize>(0)?,
                    [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?],
                ))
            },
        )?;
        (self.unread, self.counts) = numbers;
        #[cfg(feature = "ui-tests")]
        if self.perf.is_some() {
            return Ok(());
        }
        native::badge(self.unread);
        self.update_menu_bar();
        Ok(())
    }
    fn toast(&mut self, message: &str, bad: bool, undo: Option<i64>, cx: &mut Context<Self>) {
        self.banner = Some(Banner {
            message: message.to_string(),
            bad,
            undo,
        });
        self.banner_serial += 1;
        let serial = self.banner_serial;
        let duration = if undo.is_some() {
            self.settings.undo.max(5) as u64
        } else if bad {
            7
        } else {
            4
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(duration))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.banner_serial == serial {
                    app.banner = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn receive(&mut self, account: String, event: Event, cx: &mut Context<Self>) {
        // Retain the latest sync state for a mailbox even while a different one is active.
        let sync = match &event {
            Event::Syncing => Some(SyncState::Syncing),
            Event::Synced(_) => Some(SyncState::Synced),
            Event::SyncFailed { .. } => Some(SyncState::Paused),
            _ => None,
        };
        if let Some(sync) = sync
            && let Some(jobs) = self.workers.get_mut(&account)
        {
            jobs.sync = sync;
        }
        if account != self.account()
            && !matches!(
                event,
                Event::Connected(_)
                    | Event::MailLogin(..)
                    | Event::UpdateChecked { .. }
                    | Event::UpdateProgress { .. }
                    | Event::UpdateInstalled(_)
            )
        {
            return;
        }
        match event {
            Event::Search {
                generation,
                result,
                start,
            } => {
                if generation != self.generation {
                    return;
                }
                self.searching = false;
                #[cfg(feature = "ui-tests")]
                if let Some(tx) = &self.signal {
                    let _ = tx.try_send(());
                }
                match result {
                    Ok(page) => {
                        if self.page.offset != page.offset {
                            self.scroll = UniformListScrollHandle::new();
                        }
                        if page.offset > 0 && page.rows.is_empty() {
                            self.submit(page.total.saturating_sub(1) / 50 * 50);
                            return;
                        }
                        // Assign the design palette in first-seen order. Keep it
                        // stable across reordering, filtering and reading a thread.
                        for row in &page.rows {
                            let sender = display_name(&row.sender);
                            let next = self.sender_hues.len();
                            if next < 2048 && !self.sender_hues.contains_key(sender) {
                                self.sender_hues.insert(sender.to_owned(), next);
                            }
                        }
                        self.page = page;
                        if let Some((wanted, forward)) = self.open_after.take()
                            && wanted == generation
                            && !self.page.rows.is_empty()
                        {
                            self.cursor = if forward { 0 } else { self.page.rows.len() - 1 };
                            if let Err(e) = self.open_thread(self.page.rows[self.cursor].tid, cx) {
                                self.toast(&e.to_string(), true, None, cx);
                            }
                        }
                        self.cursor = self.cursor.min(self.page.rows.len().saturating_sub(1));
                        self.finish = Some((generation, start));
                    }
                    Err(e) => {
                        self.page = Page::default();
                        if !self.hints {
                            self.toast(&e, true, None, cx);
                        }
                    }
                }
            }
            Event::MailLogin(key, result) => self.account_result(key, result, cx),
            Event::Connected(address) => {
                if let Some(jobs) = self.workers.get(&address) {
                    jobs.reauthorized();
                }
                if let Err(e) = self.switch(address, cx) {
                    self.toast(&e.to_string(), true, None, cx);
                }
            }
            Event::DraftResult(id, result) => {
                if self.uploading.as_deref() == Some(&id) {
                    self.uploading = None;
                }
                match result {
                    Ok((remote, version)) => {
                        if let Some(d) = self.draft.as_mut().filter(|v| v.id == id) {
                            d.gmail_id = remote;
                            d.gmail_version = version;
                        }
                        if let Ok(drafts) = self.db.drafts() {
                            self.drafts = drafts;
                        }
                        self.toast("已将此版本保存到 Gmail 草稿", false, None, cx);
                        if let Some(worker) = self.workers.get(self.account()) {
                            worker.refresh();
                        }
                    }
                    Err(e) => self.toast(&e, true, None, cx),
                }
            }
            Event::RemotePreferences => {
                if let Ok(s) = self.db.settings() {
                    let was = self.settings.vacation.clone();
                    let clean = self.away_form == was
                        && self.get("vacation", cx) == was.body()
                        && self.get("vacation_title", cx) == was.response_subject
                        && self.get("vac_start", cx) == Vacation::show_time(&was.start_time)
                        && self.get("vac_end", cx) == Vacation::show_time(&was.end_time);
                    self.settings.filters = s.filters;
                    self.settings.aliases = s.aliases;
                    self.settings.vacation = s.vacation;
                    if clean && was != self.settings.vacation {
                        self.away_form = self.settings.vacation.clone();
                        self.set("vacation", self.away_form.body(), cx);
                        self.set("vacation_title", &self.away_form.response_subject, cx);
                        self.set(
                            "vac_start",
                            Vacation::show_time(&self.away_form.start_time),
                            cx,
                        );
                        self.set("vac_end", Vacation::show_time(&self.away_form.end_time), cx);
                    }
                }
                if let Err(e) = self.refresh_labels() {
                    self.toast(&e.to_string(), true, None, cx);
                }
            }
            Event::Syncing => return self.update_menu_bar(),
            Event::SyncFailed { reason, retrying } => {
                self.status = if retrying {
                    format!("同步暂停 · {reason}")
                } else {
                    self.toast(&reason, true, None, cx);
                    reason
                };
                self.update_menu_bar();
            }
            Event::Status(v) => self.status = v,
            Event::Error(e) => {
                self.status = e.clone();
                self.toast(&e, true, None, cx);
            }
            Event::Changed | Event::Synced(_) | Event::Preferences(_) | Event::Imported(_) => {
                if let Event::Synced(count) = event {
                    self.status = if count == 0 {
                        "已同步".into()
                    } else {
                        format!("已同步 {count} 封")
                    };
                }
                if let Event::Imported(stats) = event {
                    let mut message = format!("已导入 {} 封邮件", stats.added);
                    if stats.duplicates > 0 {
                        message.push_str(&format!(" · {} 封重复", stats.duplicates));
                    }
                    if stats.skipped > 0 {
                        message.push_str(&format!(
                            " · 跳过 {} 项（格式、大小或读取异常）",
                            stats.skipped
                        ));
                    }
                    self.status = format!("已导入 {} 封", stats.added);
                    self.toast(&message, stats.skipped > 0, None, cx);
                }
                if let Event::Preferences(ref label) = event {
                    if self.status == "正在重建邮件索引…" {
                        self.status.clear();
                    }
                    if let Ok(s) = self.db.settings() {
                        self.settings = s;
                    }
                    self.toast(label, false, None, cx);
                }
                if let Err(e) = self.refresh_lists() {
                    self.toast(&e.to_string(), true, None, cx);
                }
                if self.reading()
                    && let Ok(messages) = self.visible_thread(self.reader.tid)
                {
                    self.set_messages(messages, cx);
                }
                self.submit(self.page.offset);
            }
            Event::Candidates(names) => {
                self.models = names;
                self.toast("已读取模型列表，选择前请核实推理位置", false, None, cx);
            }
            Event::Chunk(id, s) => {
                if id == self.ai_serial.load(Ordering::Acquire) {
                    self.ai.output.push_str(&s);
                }
            }
            Event::AiError(id, e) => {
                if id == self.ai_serial.load(Ordering::Acquire) {
                    self.ai.loading = false;
                    self.ai.error = true;
                    self.ai.output = e;
                }
            }
            Event::Completed(id, task, text, ids) => {
                if id == self.ai_serial.load(Ordering::Acquire) {
                    self.complete_ai(task, text, ids, cx);
                }
            }
            Event::UpdateChecked { manual, result } => {
                self.update.checking = false;
                match result {
                    Ok(update::CheckResult::UpToDate { latest }) => {
                        self.update.available = None;
                        self.update.latest = latest.clone();
                        self.update.error = false;
                        self.update.note = format!("当前已是最新版本（{latest}）");
                        if manual {
                            let msg = self.update.note.clone();
                            self.toast(&msg, false, None, cx);
                        }
                    }
                    Ok(update::CheckResult::Available(release)) => {
                        self.update.latest = release.tag.clone();
                        self.update.error = false;
                        self.update.note = format!("发现新版本 {}", release.tag);
                        let msg = format!("发现新版本 {}，可在设置中一键更新", release.tag);
                        self.update.available = Some(release);
                        self.toast(&msg, false, None, cx);
                    }
                    Err(e) => {
                        self.update.error = true;
                        self.update.note = e.clone();
                        if manual {
                            self.toast(&e, true, None, cx);
                        }
                    }
                }
            }
            Event::UpdateProgress { downloaded, total } => {
                self.update.downloaded = downloaded;
                self.update.total = total;
            }
            Event::UpdateInstalled(result) => {
                self.update.installing = false;
                match result {
                    Ok(_) => {
                        if self.dirty {
                            let _ = self.persist_draft(cx);
                        }
                        cx.quit();
                    }
                    Err(e) => {
                        self.update.error = true;
                        self.update.note = e.clone();
                        self.toast(&e, true, None, cx);
                    }
                }
            }
        }
        cx.notify();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "../../tests/qa/window.rs"]
mod window_tests;
