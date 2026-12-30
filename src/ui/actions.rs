use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

impl Mailbox {
    pub(super) fn persist_draft(&mut self, cx: &App) -> Result<()> {
        if let Some(mut d) = self.draft.clone() {
            d.to = self.get("to", cx);
            d.cc = self.get("cc", cx);
            d.bcc = self.get("bcc", cx);
            let body = self.editors["body"].read(cx);
            d.body = body.value.clone();
            d.styles = body.styles.clone();
            d.rich = body.rich;
            d.subject = self.get("subject", cx);
            d.updated = now();
            if !d.is_empty() {
                self.db.save_edited_draft(&mut d)?;
            } else {
                self.db.discard_draft(&d.id)?;
            }
            self.drafts = self.db.drafts()?;
            self.draft = Some(d);
            self.dirty = false;
        }
        Ok(())
    }
    fn compose(&mut self, draft: Draft, cx: &mut Context<Self>) -> Result<()> {
        if self
            .draft
            .as_ref()
            .is_some_and(|current| current.id == draft.id)
        {
            self.popup = None;
            self.minimized = false;
            self.focus("body");
            self.hints = false;
            return Ok(());
        }
        if self.dirty {
            self.persist_draft(cx)?;
        }
        self.stop_ai(cx);
        for (field, value) in [
            ("to", &draft.to),
            ("cc", &draft.cc),
            ("bcc", &draft.bcc),
            ("subject", &draft.subject),
            ("body", &draft.body),
        ] {
            self.set(field, value, cx);
        }
        self.editors["body"].update(cx, |e, cx| {
            e.rich = draft.rich;
            if draft.styles.valid(&draft.body) {
                e.styles = draft.styles.clone();
            }
            e.start(cx);
        });
        self.show_cc = !draft.cc.is_empty() || !draft.bcc.is_empty();
        self.focus(if draft.to.is_empty() { "to" } else { "body" });
        self.draft = Some(draft);
        self.popup = None;
        self.minimized = false;
        self.expanded_draft = false;
        self.dirty = false;
        self.hints = false;
        Ok(())
    }
    pub(super) fn stop_ai(&mut self, cx: &mut Context<Self>) {
        if self.editors["body"].read(cx).suggesting() {
            self.editors["body"].update(cx, |e, cx| e.suggest(usize::MAX, "", cx));
        }
        self.ai_serial.fetch_add(1, Ordering::AcqRel);
        self.ai = Answer::default();
    }
    pub(super) fn switch(&mut self, address: String, cx: &mut Context<Self>) -> Result<()> {
        self.persist_draft(cx)?;
        ensure!(self.uploading.is_none(), "正在同步草稿，请稍候再切换账号");
        let db = runtime::open_account(&address)?;
        let settings = db.settings()?;
        ensure!(settings.account == address, "账号数据不匹配");
        self.stop_ai(cx);
        self.close_server(cx);
        if !self.directory.accounts.contains(&address) {
            self.directory.accounts.push(address.clone());
        }
        self.directory.active = address.clone();
        self.directory.save()?;
        if !self.workers.contains_key(&address) {
            self.workers.insert(
                address.clone(),
                Jobs::start(address.clone(), self.tx.clone()),
            );
        }
        self.db = db;
        let next_db_path = account_path(&address);
        self.web_db_path = next_db_path.clone();
        if let Some(web) = &mut self.web {
            web.host.set_db_path(next_db_path.clone());
            web.last_digest = 0;
        }
        self.searcher = Searcher::new(next_db_path, address, self.tx.clone());
        self.settings = settings;
        self.models.clear();
        self.sender_hues.clear();
        self.unsubscribe = None;
        self.edit_label = None;
        self.removing_rule.clear();
        self.discarding_draft.clear();
        self.apply_label = false;
        self.filter_changes = Delta::default();
        self.label_changes = Delta::default();
        self.model_more = false;
        self.include_attachment = false;
        self.include_hidden = false;
        self.advanced_more = false;
        self.smaller = false;
        self.show_files = false;
        self.scroll = UniformListScrollHandle::new();
        self.label_color.clear();
        self.subscriptions.clear();
        self.open_after = None;
        self.keyboard_cursor = false;
        self.hint_idx = None;
        self.settings_to_fields(cx);
        self.reader = Reader::default();
        self.category = 0;
        self.folder = "in:inbox".into();
        self.query.clear();
        self.set("q", "", cx);
        self.screen = Screen::Mail;
        self.popup = None;
        self.draft = None;
        self.dirty = false;
        self.hints = false;
        self.selection.clear();
        for k in [
            "to",
            "cc",
            "bcc",
            "body",
            "subject",
            "date",
            "rule",
            "label",
            "from",
            "recipient",
            "title",
            "contains",
            "exclude",
            "file",
            "size",
            "after",
            "before",
        ] {
            self.set(k, "", cx);
        }
        self.editors.retain(|k, _| !k.starts_with("amp_"));
        self.status.clear();
        self.banner = None;
        self.page = Page::default();
        self.sort = Sort::Recent;
        self.cursor = 0;
        self.star_target = 0;
        self.undo_seconds = self.settings.undo;
        self.refresh_lists()?;
        self.submit(0);
        self.focus("root");
        Ok(())
    }
    fn update_settings(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let mut prefs = self.settings.clone();
        if self.account() == LOCAL {
            prefs.aliases = mime::addresses(&self.get("identity", cx))?;
        }
        let key = self.get("key", cx);
        let endpoint = self.get("endpoint", cx);
        let model = self.get("model", cx);
        if !endpoint.is_empty() {
            native::validate_local(endpoint.trim())?;
        }
        if self.local_confirm {
            ensure!(!endpoint.trim().is_empty(), "请填写本机模型地址");
            ensure!(!model.trim().is_empty(), "请填写模型名称");
        }
        if endpoint.trim() != prefs.model_url {
            prefs.model_key_saved = false;
        }
        if !key.is_empty() {
            ensure!(!endpoint.trim().is_empty(), "请填写模型地址");
            native::put_secret(&ai::key(self.account(), &endpoint), &key)?;
            prefs.model_key_saved = true;
        }
        prefs.model_local_confirmed = self.local_confirm;
        prefs.model = model.trim().to_owned();
        prefs.model_url = endpoint.trim().to_owned();
        prefs.signature = self.get("signature", cx);
        prefs.translation = self.get("translation", cx);
        prefs.undo = self.undo_seconds;
        self.settings = self.db.save_local_preferences(&prefs)?;
        self.set("key", "", cx);
        Ok(())
    }
    pub(super) fn start_update_check(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.update.checking || self.update.installing {
            return;
        }
        self.update.checking = true;
        self.update.error = false;
        self.update.note = "正在检查 GitHub Release…".into();
        let tx = self.tx.clone();
        let account = self.account().to_owned();
        std::thread::spawn(move || {
            let result = update::check().map_err(|e| e.to_string());
            runtime::report(&tx, &account, Event::UpdateChecked { manual, result });
        });
        cx.notify();
    }
    fn start_update_install(&mut self) -> Result<()> {
        if self.update.installing {
            return Ok(());
        }
        let Some(release) = self.update.available.clone() else {
            bail!("当前没有可安装的新版本");
        };
        let _ = update::current_app_bundle()?;
        self.update.installing = true;
        self.update.downloaded = 0;
        self.update.total = release.asset_size;
        self.update.error = false;
        self.update.note = format!("正在下载 {} 并校验安装包…", release.tag);
        let tx = self.tx.clone();
        let account = self.account().to_owned();
        std::thread::spawn(move || {
            let mut reported = 0u64;
            let progress_tx = tx.clone();
            let progress_acc = account.clone();
            let res = update::download_and_install(&release, |downloaded, total| {
                if downloaded == total || downloaded.saturating_sub(reported) >= 131_072 {
                    reported = downloaded;
                    runtime::report(
                        &progress_tx,
                        &progress_acc,
                        Event::UpdateProgress { downloaded, total },
                    );
                }
            })
            .map(|()| release.tag.clone())
            .map_err(|e| e.to_string());
            runtime::report(&tx, &account, Event::UpdateInstalled(res));
        });
        Ok(())
    }
    pub(super) fn launch(&self, job: impl FnOnce(Store) -> Result<Event> + Send + 'static) {
        let a = self.account().to_string();
        runtime::background(a.clone(), self.tx.clone(), move || {
            job(runtime::open_account(&a)?)
        });
    }
    pub(super) fn visible_thread(&self, tid: i64) -> Result<Vec<Message>> {
        let mut messages = self.db.thread(tid)?;
        if !query::parse(&self.query_string()).is_ok_and(|q| q.include_hidden()) {
            messages.retain(|m| bits::labels(&m.labels) & HIDDEN == 0);
        }
        Ok(messages)
    }
    pub(super) fn set_messages(&mut self, msgs: Vec<Message>, cx: &mut Context<Self>) {
        let changed = self.reader.messages.last().map(|m| (m.id, &m.amp))
            != msgs.last().map(|m| (m.id, &m.amp));
        if changed {
            self.stop_ai(cx);
            self.editors.retain(|k, _| !k.starts_with("amp_"));
            self.reader.panels.clear();
            self.reader.amp = msgs
                .last()
                .map(|m| markup::Amp::decode(&m.amp))
                .unwrap_or_default();
            if let Some(m) = msgs.last() {
                self.reader.expanded.insert(m.id);
            }
            for i in 0..self.reader.amp.fields.len() {
                let f = &self.reader.amp.fields[i];
                if matches!(f.kind.as_str(), "checkbox" | "select" | "radio") {
                    continue;
                }
                let (label, value, multiline) =
                    (f.label.clone(), f.value.clone(), f.kind == "textarea");
                let key = format!("amp_{i}");
                self.add_editor(&key, &label, cx);
                self.set(&key, value, cx);
                if multiline {
                    self.editors[&key].update(cx, |e, _| e.multiline = true);
                }
            }
        }
        if msgs.is_empty() {
            self.reader = Reader::default();
            return;
        }
        self.reader.messages = msgs;
    }
    pub(super) fn open_thread(&mut self, tid: i64, cx: &mut Context<Self>) -> Result<()> {
        self.stop_ai(cx);
        if let Some(i) = self.page.rows.iter().position(|s| s.tid == tid) {
            self.cursor = i;
        }
        let mut msgs = self.visible_thread(tid)?;
        ensure!(!msgs.is_empty(), "会话已移除");
        if msgs.len() == 1
            && let Some(id) = msgs[0].uid.strip_prefix("local:draft:")
        {
            let draft = self
                .db
                .drafts()?
                .into_iter()
                .find(|v| v.id == id)
                .context("请先从回收站或垃圾邮件中恢复草稿")?;
            return self.compose(draft, cx);
        }
        let mut expanded: BTreeSet<_> = msgs
            .iter()
            .filter(|m| m.has(UNREAD))
            .map(|m| m.id)
            .collect();
        let unread = expanded.iter().copied().collect::<Vec<_>>();
        let mut quotes = BTreeSet::new();
        if !self.query.is_empty()
            && let Some(row) = self.page.rows.iter().find(|r| r.tid == tid)
        {
            expanded.insert(row.id);
            let words = self
                .page
                .highlights
                .iter()
                .filter(|t| !t.is_empty())
                .take(32)
                .map(|t| t.to_ascii_lowercase())
                .collect::<Vec<_>>();
            if !words.is_empty() {
                for msg in &msgs {
                    let content = msg.text.to_ascii_lowercase();
                    if words.iter().any(|word| content.contains(word)) {
                        expanded.insert(msg.id);
                        let (_, quote) = mime::split_quote(&content);
                        if !quote.is_empty() && words.iter().any(|word| quote.contains(word)) {
                            quotes.insert(msg.id);
                        }
                    }
                }
            }
        }
        if !unread.is_empty() {
            self.db
                .modify(&unread, &Delta::new(&[], &["UNREAD"]), self.remote_flags())?;
            for m in &mut msgs {
                m.labels.retain(|l| l != "UNREAD");
            }
        }
        if let Some(last) = msgs.last() {
            expanded.insert(last.id);
        }
        self.db.opened(tid)?;
        self.reader = Reader {
            tid,
            expanded,
            quotes,
            ..Default::default()
        };
        self.set_messages(msgs, cx);
        self.hints = false;
        self.selection.clear();
        self.popup = None;
        self.show_files = false;
        self.screen = Screen::Mail;
        self.refresh_lists()?;
        self.submit(self.page.offset);
        self.focus("root");
        Ok(())
    }
    fn targets(&self) -> Result<Vec<i64>> {
        let mut out = vec![];
        let tids = if !self.selection.is_empty() {
            self.selection.iter().copied().collect::<Vec<_>>()
        } else if self.reading() {
            vec![self.reader.tid]
        } else {
            vec![self.page.rows.get(self.cursor).context("请先选择邮件")?.tid]
        };
        let exclude = if query::parse(&self.query_string())?.include_hidden() {
            0
        } else {
            HIDDEN
        };
        for tid in tids {
            out.extend(self.db.ids(
                "SELECT id FROM mail WHERE tid=? AND (flags & ?)=0",
                rusqlite::params![tid, exclude],
            )?);
        }
        Ok(out)
    }
    fn apply(&mut self, change: Delta, leave: bool, cx: &mut Context<Self>) -> Result<()> {
        let ids = self.targets()?;
        self.db.modify(&ids, &change, self.remote_flags())?;
        if leave {
            self.reader = Reader::default();
            self.stop_ai(cx);
        } else if self.reading() {
            self.set_messages(self.visible_thread(self.reader.tid)?, cx);
        }
        self.selection.clear();
        self.popup = None;
        self.refresh_lists()?;
        self.submit(self.page.offset);
        self.toast(&format!("已更新 {} 封邮件", ids.len()), false, None, cx);
        Ok(())
    }
    // Start AppKit work only after GPUI has released the event's mutable App
    // borrow. Never apply a late selection to another account or a closed window.
    pub(super) fn file_panel<T: 'static>(
        &mut self,
        w: &Window,
        cx: &mut Context<Self>,
        panel: impl Future<Output = T> + 'static,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) -> Result<()> + 'static,
    ) {
        if self.file_panel_open {
            return;
        }
        self.file_panel_open = true;
        let account = self.account().to_owned();
        cx.spawn_in(w, async move |this, cx| {
            let result = panel.await;
            let _ = this.update_in(cx, |app, w, cx| {
                app.file_panel_open = false;
                if app.account() == account
                    && let Err(e) = apply(app, result, w, cx)
                {
                    app.toast(&e.to_string(), true, None, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn message_file(&self, id: i64, slot: usize) -> Result<PathBuf> {
        let m = self.db.message(id)?;
        let part = m.parts.get(slot).context("附件不可用")?;
        let name = mime::safe_name(&part.name);
        let dir = account_path(self.account())
            .parent()
            .context("无效账号目录")?
            .join("attachments")
            .join(format!("{id}-{slot}"));
        mailgull::store::private_dir(&dir)?;
        let path = dir.join(name);
        let data = self.db.attachment(id, slot)?;
        native::write_attachment(&path, &data)?;
        Ok(path)
    }
    fn schedule(&mut self, ts: i64, cx: &mut Context<Self>) -> Result<()> {
        ensure!(self.uploading.is_none(), "正在同步草稿，请稍候再发送");
        ensure!(self.account() != LOCAL, "请先连接邮箱再发送");
        self.persist_draft(cx)?;
        let d = self.draft.as_ref().context("没有可发送的草稿")?;
        let id = outbox::schedule(&self.db, d, self.account(), ts)?;
        self.draft = None;
        self.popup = None;
        self.dirty = false;
        self.stop_ai(cx);
        self.refresh_lists()?;
        self.submit(self.page.offset);
        self.focus("root");
        self.toast(
            if ts > now() + self.settings.undo as i64 + 2 {
                "已设定本机定时发送"
            } else {
                "邮件等待发送"
            },
            false,
            Some(id),
            cx,
        );
        Ok(())
    }
    fn fill_search_form(&mut self, q: &str, cx: &mut Context<Self>) {
        let form = query::forms::Form::read(q);
        for name in query::forms::FIELDS {
            self.set(name, form.fields.get(name).cloned().unwrap_or_default(), cx);
        }
        self.include_attachment = form.attachment;
        self.include_hidden = form.anywhere;
        self.advanced_more = self.include_hidden || !self.get("file", cx).is_empty();
        self.smaller = form.smaller;
        self.focus("from");
    }
    fn query_from_form(&self, cx: &App) -> String {
        query::forms::Form {
            fields: query::forms::FIELDS
                .into_iter()
                .map(|name| (name, self.get(name, cx)))
                .collect(),
            attachment: self.include_attachment,
            anywhere: self.include_hidden,
            smaller: self.smaller,
        }
        .query()
    }
    fn search(&mut self, q: String, cx: &mut Context<Self>) -> Result<()> {
        query::parse(&q)?;
        if self.banner.as_ref().is_some_and(|b| b.undo.is_none()) {
            self.banner = None;
        }
        self.set("q", &q, cx);
        self.query = q;
        self.cursor = 0;
        self.keyboard_cursor = false;
        self.hint_idx = None;
        self.selection.clear();
        self.hints = false;
        self.screen = Screen::Mail;
        self.reader = Reader::default();
        self.popup = None;
        self.focus("root");
        self.stop_ai(cx);
        self.db.remember_query(&self.query)?;
        self.scroll = UniformListScrollHandle::new();
        self.submit(0);
        Ok(())
    }
    pub(super) fn ask(&mut self, task: Assist, cx: &mut Context<Self>) -> Result<()> {
        self.ask_for(task, None, cx)
    }
    fn ask_for(&mut self, task: Assist, single: Option<i64>, cx: &mut Context<Self>) -> Result<()> {
        let args = match task {
            Assist::Complete => self.editors["body"].read(cx).prefix().to_owned(),
            Assist::Polish | Assist::Friendly | Assist::Shorten | Assist::Proofread => {
                self.get("body", cx)
            }
            Assist::Overview if !self.ai.question.is_empty() => self.ai.question.clone(),
            Assist::Interpret | Assist::Overview => self.get("q", cx),
            _ => String::new(),
        };
        if task == Assist::Interpret
            && let Some(q) = ai::local_intent(&args, chrono::Local::now().date_naive())
        {
            self.search(q, cx)?;
            if !self.settings.model_local_confirmed {
                self.toast(
                    "已按本地识别的条件检索，配置本机模型后可生成摘要",
                    false,
                    None,
                    cx,
                );
                return Ok(());
            }
        }
        ensure!(
            self.settings.model_local_confirmed,
            "请先在设置中配置已核实的本机模型"
        );
        let ids = if let Some(id) = single {
            ensure!(
                self.reader.messages.iter().any(|m| m.id == id),
                "邮件已更改，请刷新"
            );
            vec![id]
        } else {
            match task {
                Assist::Interpret
                | Assist::Complete
                | Assist::Polish
                | Assist::Friendly
                | Assist::Shorten
                | Assist::Proofread => vec![],
                Assist::Overview => self.page.rows.iter().take(20).map(|r| r.id).collect(),
                Assist::Card => self
                    .reader
                    .messages
                    .last()
                    .map(|m| vec![m.id])
                    .unwrap_or_default(),
                Assist::Inbox => self.db.ids(
                    "SELECT id FROM mail WHERE (flags & ?1)=?2 ORDER BY ts DESC LIMIT 32",
                    rusqlite::params![INBOX | HIDDEN, INBOX],
                )?,
                _ => self
                    .reader
                    .messages
                    .iter()
                    .rev()
                    .take(10)
                    .rev()
                    .map(|m| m.id)
                    .collect(),
            }
        };
        ensure!(
            !ids.is_empty() || !args.trim().is_empty(),
            "没有可用的邮件或文字"
        );
        if task == Assist::Overview {
            ensure!(!ids.is_empty(), "没有找到可用于摘要的原邮件");
        }
        self.stop_ai(cx);
        let num = self.ai_serial.fetch_add(1, Ordering::AcqRel) + 1;
        self.ai = Answer {
            action: Some(task),
            loading: true,
            sources: ids.clone(),
            ..Default::default()
        };
        if matches!(task, Assist::Interpret | Assist::Overview) {
            self.ai.question = args.clone();
        }
        if task == Assist::Complete {
            self.ai.completion_at = args.len();
            self.focus("body");
        }
        self.hints = false;
        runtime::run_ai(
            self.tx.clone(),
            self.settings.clone(),
            task,
            num,
            self.ai_serial.clone(),
            args,
            ids,
        );
        Ok(())
    }
    pub(super) fn complete_ai(
        &mut self,
        task: Assist,
        text: String,
        ids: Vec<i64>,
        cx: &mut Context<Self>,
    ) {
        self.ai.loading = false;
        self.ai.output = text.clone();
        self.ai.sources = ids;
        if matches!(task, Assist::Summary | Assist::Overview) {
            (self.ai.output, self.ai.citations) = ai::citations(&text, self.ai.sources.len());
        } else if task == Assist::Interpret {
            let q = text.trim().to_string();
            let question = self.ai.question.clone();
            if let Err(e) = self.search(q, cx) {
                self.toast(&e.to_string(), true, None, cx);
            } else {
                self.ai.question = question;
                self.ai.action = Some(Assist::Interpret);
                self.ai.output = "正在整理检索结果…".into();
            }
        } else if task == Assist::Reply {
            self.ai.replies = ai::replies(&text);
            if self.ai.replies.is_empty() {
                self.ai.error = true;
                self.ai.output = "无法解析回复建议，请重试".into();
            } else {
                self.ai.output = self.ai.replies.join("\n\n");
            }
        } else if task == Assist::Complete {
            let at = self.ai.completion_at;
            self.editors["body"].update(cx, |e, cx| e.suggest(at, &text, cx));
        } else if task == Assist::Inbox {
            match ai::inbox(&text, &self.ai.sources) {
                Ok(items) => self.ai.items = items,
                Err(e) => {
                    self.ai.error = true;
                    self.ai.output = e.to_string();
                }
            }
        } else if task == Assist::Card {
            let title = self
                .reader
                .messages
                .last()
                .map_or("智能提取", |m| m.subject.as_str());
            let extracted = ai::json_result(&text)
                .ok()
                .map(|v| mailgull::cards::from_json(&v, title))
                .unwrap_or_default();
            self.ai.cards = extracted.clone();
            self.ai.output = if extracted.is_empty() {
                "未识别到可靠的卡片信息".into()
            } else {
                extracted
                    .iter()
                    .map(|v| {
                        format!(
                            "{}　{}\n{}",
                            v.kind,
                            v.title,
                            v.lines
                                .iter()
                                .map(|(k, v)| format!("{k}　{v}"))
                                .collect::<Vec<_>>()
                                .join("\n")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
        }
    }
    pub(crate) fn open_urls(&mut self, urls: Vec<String>, w: &mut Window, cx: &mut Context<Self>) {
        if self.popup == Some(Popup::Server) {
            self.close_server(cx);
            self.popup = None;
        }
        let result = (|| -> Result<()> {
            let mut files = vec![];
            for raw in urls {
                let url = url::Url::parse(&raw)?;
                match url.scheme() {
                    "mailto" => {
                        let mut draft = mime::mailto(&url)?;
                        if !self.settings.signature.is_empty() {
                            draft
                                .body
                                .push_str(&format!("\n\n{}", self.settings.signature));
                        }
                        self.compose(draft, cx)?;
                        self.toast("由邮件链接生成，请确认所有收件人和正文", false, None, cx);
                    }
                    "file" => files.push(
                        url.to_file_path()
                            .map_err(|_| anyhow::anyhow!("只接受本机文件"))?,
                    ),
                    _ => bail!("不支持此链接"),
                }
            }
            if !files.is_empty() {
                self.execute(Act::ImportFiles(files), w, cx)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.toast(&e.to_string(), true, None, cx);
        }
        cx.notify();
    }
    pub(super) fn perform(&mut self, action: Act, w: &mut Window, cx: &mut Context<Self>) {
        mailgull::store::foreground_activity();
        if let Err(e) = self.execute(action, w, cx) {
            self.toast(&e.to_string(), true, None, cx);
        }
        cx.notify();
    }
    fn execute(&mut self, a: Act, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        if self.popup == Some(Popup::Server) && !matches!(a, Act::Server(_) | Act::Close) {
            return Ok(());
        }
        match a {
            Act::Server(a) => self.server_action(a, cx)?,
            Act::IconLocation(icons) => {
                self.set_menu_bar(icons, self.directory.menu_status, w, cx)?
            }
            Act::Collapse => self.collapsed = !self.collapsed,
            Act::ToggleMore => self.more = !self.more,
            Act::Nav(folder) => {
                self.category = 0;
                self.folder = folder;
                self.sort = Sort::Recent;
                self.search(String::new(), cx)?;
            }
            Act::Tab(i) => {
                self.category = i;
                self.sort = Sort::Recent;
                self.search(String::new(), cx)?;
            }
            Act::Screen(s) => {
                self.screen = s;
                self.reader = Reader::default();
                self.popup = None;
                self.hints = false;
                self.selection.clear();
                self.stop_ai(cx);
                if self.draft.is_some() {
                    self.persist_draft(cx)?;
                    self.minimized = true;
                }
                self.refresh_lists()?;
                self.focus("root");
                match s {
                    Screen::Settings => {
                        self.preference = Preference::Appearance;
                        self.settings = self.db.settings()?;
                        self.settings_to_fields(cx);
                    }
                    Screen::InboxAI if self.settings.model_local_confirmed => {
                        self.ask(Assist::Inbox, cx)?
                    }
                    _ => {}
                }
            }
            Act::Preference(page) => {
                if self.screen != Screen::Settings {
                    self.execute(Act::Screen(Screen::Settings), w, cx)?;
                }
                self.popup = None;
                self.preference = page;
                self.focus("root");
            }
            Act::Toggle(p) => {
                self.menu_anchor = Bounds::centered_at(w.mouse_position(), size(px(30.), px(30.)));
                let previous = self.popup;
                self.hints = false;
                self.popup = if self.popup == Some(p) { None } else { Some(p) };
                if self.popup.is_some() {
                    match p {
                        Popup::Advanced | Popup::RuleMatch => {
                            self.fill_search_form(&self.get("q", cx), cx)
                        }
                        Popup::Smart => {
                            self.set("ask", "", cx);
                            self.focus("ask");
                        }
                        Popup::ApplyLabel => {
                            self.label_changes = Delta::default();
                            self.focus("root");
                        }
                        Popup::LabelEdit => {
                            self.apply_label = previous == Some(Popup::ApplyLabel);
                            self.edit_label = None;
                            self.label_color = if self.gmail() {
                                String::new()
                            } else {
                                "#2578ed".into()
                            };
                            self.set("label", "", cx);
                            self.focus("label");
                        }
                        Popup::Schedule | Popup::Snooze | Popup::RowSnooze(_) => {
                            self.set(
                                "date",
                                (chrono::Local::now() + chrono::Duration::hours(1))
                                    .format("%Y-%m-%d %H:%M")
                                    .to_string(),
                                cx,
                            );
                            self.focus("date");
                        }
                        Popup::Rule => {
                            self.filter_changes = Delta::default();
                            self.set("rule", &self.query, cx);
                            self.focus("rule");
                        }
                        _ => self.focus("root"),
                    }
                }
            }
            Act::Close => {
                if self.popup == Some(Popup::Server) {
                    self.close_server(cx);
                }
                if self.popup.take().is_some() || self.hints {
                    self.hints = false;
                    self.root.focus(w, cx);
                } else if self.draft.is_some() && !self.minimized {
                    self.execute(Act::SaveDraft, w, cx)?;
                } else if self.reading() {
                    self.execute(Act::Back, w, cx)?;
                } else if self.screen != Screen::Mail {
                    self.screen = Screen::Mail;
                    self.stop_ai(cx);
                    self.submit(0);
                } else {
                    self.selection.clear();
                    self.banner = None;
                    self.focus("root");
                }
            }
            Act::Search => self.search(self.get("q", cx), cx)?,
            Act::Clear => {
                self.sort = Sort::Recent;
                self.search("".into(), cx)?;
                self.focus("q");
            }
            Act::ChooseQuery(v) if v.ends_with(':') => {
                self.set("q", &v, cx);
                self.query = v;
                self.hint_idx = None;
                self.focus("q");
                self.hints = true;
            }
            Act::ChooseQuery(v) => self.search(v, cx)?,
            Act::SmartQuery(example) => {
                ensure!(self.popup == Some(Popup::Smart), "请先打开智能搜信");
                let question = example.map_or_else(|| self.get("ask", cx), str::to_owned);
                ensure!(!question.trim().is_empty(), "请输入搜索内容");
                self.set("q", &question, cx);
                self.query = question;
                self.popup = None;
                self.focus("root");
                self.ask(Assist::Interpret, cx)?;
            }
            Act::Advanced => self.search(self.query_from_form(cx), cx)?,
            Act::ResetAdvanced => self.fill_search_form("", cx),
            Act::RuleFromForm => {
                if self.popup == Some(Popup::RuleMatch) {
                    ensure!(
                        !self.query_from_form(cx).trim().is_empty(),
                        "请至少填写一个匹配条件"
                    );
                }
                self.popup = Some(Popup::Rule);
                self.filter_changes = Delta::default();
                self.set("rule", self.query_from_form(cx), cx);
                self.focus("rule");
            }
            Act::SelectPage => {
                self.popup = None;
                self.selection = self.page.rows.iter().map(|m| m.tid).collect();
            }
            Act::SelectMatching(condition) => {
                self.popup = None;
                self.selection = self
                    .page
                    .rows
                    .iter()
                    .filter(|m| condition.is_some_and(|(flag, yes)| m.has(flag) == yes))
                    .map(|m| m.tid)
                    .collect();
            }
            Act::RemoveChip(index) => {
                let mut parts = query::forms::display_clauses(&self.query);
                if index < parts.len() {
                    parts.remove(index);
                    self.search(parts.join(" "), cx)?;
                }
            }
            Act::Chip(condition) => {
                let q = query::forms::toggle(&self.get("q", cx), &condition)?;
                self.search(q, cx)?;
            }
            Act::Sort => {
                self.sort = if self.sort == Sort::Recent {
                    Sort::Relevant
                } else {
                    Sort::Recent
                };
                self.submit(0);
            }
            Act::Page(next) => {
                if self.reading() {
                    let i = self.page.rows.iter().position(|s| s.tid == self.reader.tid);
                    let index = if next {
                        i.map(|index| index + 1).or(Some(self.cursor))
                    } else {
                        i.unwrap_or(self.cursor).checked_sub(1)
                    };
                    if let Some(item) = index.and_then(|n| self.page.rows.get(n)) {
                        self.open_thread(item.tid, cx)?;
                    } else if next && self.page.offset + 50 < self.page.total
                        || !next && self.page.offset >= 50
                    {
                        self.submit(if next {
                            self.page.offset + 50
                        } else {
                            self.page.offset - 50
                        });
                        self.open_after = Some((self.generation, next));
                    }
                } else {
                    self.selection.clear();
                    self.cursor = 0;
                    if next && self.page.offset + 50 < self.page.total {
                        self.submit(self.page.offset + 50);
                    }
                    if !next && self.page.offset >= 50 {
                        self.submit(self.page.offset - 50);
                    }
                }
            }
            Act::Refresh => {
                if self.remote() {
                    outbox::resume_offline(&self.db)?;
                    if let Some(worker) = self.workers.get(self.account()) {
                        worker.refresh();
                    }
                    self.status = "正在同步…".into();
                } else {
                    self.toast("本地邮箱已刷新", false, None, cx);
                }
                self.refresh_lists()?;
                self.submit(self.page.offset);
            }
            Act::ToggleAll => {
                if self.selection.len() == self.page.rows.len() {
                    self.selection.clear();
                } else {
                    self.selection = self.page.rows.iter().map(|m| m.tid).collect();
                }
            }
            Act::Select(tid) => {
                if !self.selection.remove(&tid) {
                    self.selection.insert(tid);
                }
            }
            Act::Star(id, color) => {
                let m = self.db.message(id)?;
                let mut d = if m.has(STAR) && m.star == color {
                    Delta::new(&[], &["STARRED"])
                } else {
                    Delta::new(&["STARRED"], &[])
                };
                d.star = Some(color);
                self.db.modify(&[id], &d, self.remote_flags())?;
                self.popup = None;
                if self.reading() {
                    self.set_messages(self.visible_thread(self.reader.tid)?, cx);
                }
                self.submit(self.page.offset);
            }
            Act::ShowStars(id) => {
                self.menu_anchor = Bounds::centered_at(w.mouse_position(), size(px(30.), px(30.)));
                self.star_target = id;
                self.popup = Some(Popup::Stars);
            }
            Act::OpenHint(tid) => {
                ensure!(
                    self.hint_threads().iter().any(|s| s.tid == tid),
                    "搜索结果已变化，请重新选择"
                );
                self.db.remember_query(&self.query)?;
                self.open_thread(tid, cx)?;
            }
            Act::Open(tid) => self.open_thread(tid, cx)?,
            Act::OpenMsg(id) | Act::AiSource(id) => {
                let tid = self.db.summary(id, 1)?.tid;
                self.open_thread(tid, cx)?;
                self.reader.expanded.insert(id);
            }
            Act::Back => {
                self.reader = Reader::default();
                self.popup = None;
                self.stop_ai(cx);
                self.focus("root");
            }
            Act::RowAction(tid, action) => {
                ensure!(
                    !self.reading()
                        && self.screen == Screen::Mail
                        && self.page.rows.iter().any(|m| m.tid == tid),
                    "邮件列表已变化，请重新选择"
                );
                // Row shortcuts use the existing conversation actions. Never apply
                // them to a different row or an unrelated multi-selection.
                let mut previous = std::mem::replace(&mut self.selection, BTreeSet::from([tid]));
                let result = self.execute(*action, w, cx);
                if result.is_ok() {
                    previous.remove(&tid);
                }
                self.selection = previous;
                result?;
            }
            Act::Mark(kind) => {
                let (mut delta, leave) = match kind.as_str() {
                    "archive" => (Delta::new(&[], &["INBOX"]), true),
                    "inbox" => (
                        Delta::new(&["INBOX"], &["SPAM", "TRASH", "SNOOZED", "MUTED"]),
                        true,
                    ),
                    "spam" => (Delta::new(&["SPAM"], &["INBOX", "TRASH", "SNOOZED"]), true),
                    "trash" => (Delta::new(&["TRASH"], &["INBOX", "SPAM", "SNOOZED"]), true),
                    "read" => (Delta::new(&[], &["UNREAD"]), false),
                    "unread" => (Delta::new(&["UNREAD"], &[]), true),
                    "important" => (Delta::new(&["IMPORTANT"], &[]), false),
                    "unimportant" => (Delta::new(&[], &["IMPORTANT"]), false),
                    "mute" => (Delta::new(&["MUTED"], &["INBOX", "SNOOZED"]), true),
                    "star" => (Delta::new(&["STARRED"], &[]), false),
                    "unstar" => (Delta::new(&[], &["STARRED"]), false),
                    _ => bail!("无法识别该操作"),
                };
                if matches!(kind.as_str(), "trash" | "spam" | "inbox" | "mute") {
                    delta.snooze = Some(0);
                }
                self.apply(delta, leave, cx)?;
            }
            Act::MoveTo(role) => {
                ensure!(self.popup == Some(Popup::MoveFolder), "请先选择收件文件夹");
                let ids = self.targets()?;
                let source = self
                    .folders
                    .iter()
                    .find(|(uid, _)| self.folder == format!("label:\"{uid}\""))
                    .map_or("", |(uid, _)| uid.as_str());
                let moved = mail::move_to(&self.db, &ids, &role, source)?;
                self.reader = Reader::default();
                self.stop_ai(cx);
                self.selection.clear();
                self.popup = None;
                self.refresh_lists()?;
                self.submit(self.page.offset);
                self.toast(&format!("已将 {moved} 封邮件加入移动队列"), false, None, cx);
            }
            Act::KeepLocal(id) => {
                ensure!(self.popup == Some(Popup::KeepLocal(id)), "请确认停止同步");
                mail::keep_local(&self.db, id)?;
                self.popup = None;
                self.refresh_lists()?;
                self.toast("已停止重试，本机邮件保留", false, None, cx);
            }
            Act::Label(name) => {
                ensure!(!name.starts_with("imap-folder:"), "请使用移动到文件夹");
                let ids = self.targets()?;
                let all = ids.iter().all(|&id| {
                    self.db
                        .summary(id, 1)
                        .is_ok_and(|s| s.labels.contains(&name))
                });
                if self.popup == Some(Popup::ApplyLabel) {
                    let pending = if all {
                        &mut self.label_changes.remove
                    } else {
                        &mut self.label_changes.add
                    };
                    if pending.contains(&name) {
                        pending.retain(|v| v != &name);
                    } else {
                        pending.push(name);
                    }
                } else {
                    let d = if all {
                        Delta::new(&[], &[&name])
                    } else {
                        Delta::new(&[&name], &[])
                    };
                    self.apply(d, false, cx)?;
                }
            }
            Act::ApplyLabels => {
                ensure!(self.popup == Some(Popup::ApplyLabel), "请先选择标签");
                let pending = &self.label_changes;
                if pending.add.is_empty() && pending.remove.is_empty() {
                    self.popup = None;
                } else {
                    self.apply(pending.clone(), false, cx)?;
                }
            }
            Act::EditLabel(id) => {
                ensure!(!id.starts_with("imap-folder:"), "请在服务器管理此文件夹");
                let (_, name) = self
                    .folders
                    .iter()
                    .find(|(k, _)| k == &id)
                    .context("没有找到标签")?;
                self.set("label", name, cx);
                self.apply_label = false;
                self.label_color.clear();
                self.edit_label = Some(id);
                self.popup = Some(Popup::LabelEdit);
                self.focus("label");
            }
            Act::LabelColor(color) => self.label_color = color,
            Act::SaveLabel => {
                let label = self.get("label", cx).trim().to_string();
                let editing = self.edit_label.clone();
                ensure!(
                    !label.split('/').any(|s| s.trim().is_empty())
                        && !label.chars().any(char::is_control)
                        && !self.folders.iter().any(|(k, n)| Some(k) != editing.as_ref()
                            && n.to_lowercase() == label.to_lowercase()),
                    "请填写完整且不重复的标签名称"
                );
                let color = self.label_color.clone();
                let remote =
                    self.gmail() && editing.as_ref().is_none_or(|id| !id.starts_with("local:"));
                let targets = if self.apply_label {
                    self.targets()?
                } else {
                    Vec::new()
                };
                self.popup = None;
                self.launch(move |db| {
                    let id = if remote {
                        gmail::save_label(
                            &mut oauth::Access::new(&db.settings()?),
                            editing.as_deref(),
                            &label,
                            &color,
                        )?
                    } else {
                        editing.unwrap_or_else(|| format!("local:{}", unique()))
                    };
                    db.save_label(&id, &label, &color, &targets, remote)?;
                    Ok(Event::Preferences(if targets.is_empty() {
                        "已保存标签".into()
                    } else {
                        format!("已为 {} 封邮件添加标签", targets.len())
                    }))
                });
            }
            Act::DeleteLabel => {
                ensure!(
                    self.popup == Some(Popup::RemoveLabel),
                    "请先确认要移除的标签"
                );
                let uid = self.edit_label.clone().context("请先选择标签")?;
                self.db.check_remove_label(&uid)?;
                self.popup = None;
                let remote = self.gmail() && !uid.starts_with("local:");
                self.launch(move |db| {
                    if remote {
                        gmail::delete_label(&mut oauth::Access::new(&db.settings()?), &uid)?;
                    }
                    db.remove_label(&uid)?;
                    Ok(Event::Preferences("已移除标签，邮件保留".into()))
                });
            }
            Act::Switch(address) => self.switch(address, cx)?,
            Act::Login => {
                ensure!(self.server.pending.is_none(), "正在验证邮箱，请稍后再试");
                #[cfg(feature = "ui-tests")]
                ensure!(
                    !std::env::args_os().any(|arg| arg == "--ui-test"),
                    "自动化测试中不允许登录真实账号"
                );
                let client_id =
                    oauth::google_client_id().context("当前版本暂不支持 Google 网页登录")?;
                self.popup = None;
                self.status = "请在浏览器中完成 Google 授权…".into();
                self.launch(move |_| Ok(Event::Connected(oauth::authorize(client_id)?)));
            }
            Act::Disconnect => {
                ensure!(self.server.pending.is_none(), "正在验证邮箱，请稍后再断开");
                ensure!(self.uploading.is_none(), "正在同步草稿，请稍候再断开");
                let prev = self.account().to_owned();
                ensure!(self.remote(), "本地邮箱无需断开");
                ensure!(outbox::list(&self.db)?.is_empty(), "请先处理待发送邮件");
                if self.gmail() {
                    native::delete_secret(&format!("gmail:{prev}"))?;
                } else {
                    mail::disconnect(&self.settings)?;
                }
                self.workers.remove(&prev);
                self.directory.accounts.retain(|s| s != &prev);
                self.switch(LOCAL.into(), cx)?;
                self.toast("已断开授权，本机缓存保留", false, None, cx);
            }
            Act::Import => {
                self.file_panel(
                    w,
                    cx,
                    native::pick("选择 EML 或 MBOX 邮件文件", false),
                    |app, files, w, cx| app.execute(Act::ImportFiles(files), w, cx),
                );
            }
            Act::ImportFiles(files) => {
                if !files.is_empty() {
                    ensure!(files.iter().all(|p| p.is_file()), "只能导入邮件文件");
                    ensure!(
                        files.iter().all(|p| p.extension().is_some_and(|s| s
                            .eq_ignore_ascii_case("eml")
                            || s.eq_ignore_ascii_case("mbox"))),
                        "请选择 .eml 或 .mbox 文件"
                    );
                    self.status = "正在导入本地邮件…".into();
                    let (tx, account) = (self.tx.clone(), self.account().to_string());
                    self.launch(move |mut db| {
                        let mut last = Instant::now();
                        let report = mime::import_with_progress(&db, &files, |stats| {
                            if last.elapsed() >= Duration::from_millis(1200) {
                                runtime::report(&tx, &account, Event::Changed);
                                runtime::report(
                                    &tx,
                                    &account,
                                    Event::Status(format!("正在导入 · 已新增 {} 封", stats.added)),
                                );
                                last = Instant::now();
                            }
                        });
                        if report.is_err() {
                            runtime::report(&tx, &account, Event::Changed);
                        }
                        let stats = report?;
                        if stats.added >= 4096 {
                            runtime::report(&tx, &account, Event::Changed);
                            runtime::report(
                                &tx,
                                &account,
                                Event::Status("正在整理搜索索引…".into()),
                            );
                            if let Err(err) = db.optimize_search() {
                                bail!("已导入 {} 封邮件，索引整理未完成 · {err}", stats.added);
                            }
                        }
                        Ok(Event::Imported(stats))
                    });
                }
                self.popup = None;
            }
            Act::Rebuild => {
                self.status = "正在重建邮件索引…".into();
                self.launch(|mut db| {
                    db.rebuild_index()?;
                    db.optimize_search()?;
                    db.integrity()?;
                    Ok(Event::Preferences("索引已重建并验证".into()))
                });
            }

            Act::Compose => {
                let mut draft = Draft::blank();
                if !self.settings.signature.is_empty() {
                    draft.body = format!("\n\n{}", self.settings.signature);
                }
                self.compose(draft, cx)?;
            }
            Act::Reply(all, forward) => {
                let id = self.reader.messages.last().context("请选择邮件")?.id;
                self.execute(Act::ReplyMessage(id, all, forward), w, cx)?;
            }
            Act::ReplyMessage(id, all, forward) => {
                let m = self
                    .reader
                    .messages
                    .iter()
                    .find(|m| m.id == id)
                    .context("请选择邮件")?;
                let mut d = mime::response(m, &self.settings, all, forward);
                if forward {
                    for slot in 0..m.parts.len() {
                        d.files.push(self.message_file(m.id, slot)?);
                    }
                }
                self.compose(d, cx)?;
            }
            Act::OpenDraft(id) => {
                let d = self
                    .drafts
                    .iter()
                    .find(|d| d.id == id)
                    .context("草稿不存在")?
                    .clone();
                self.compose(d, cx)?;
            }
            Act::EditGmail(id) => {
                let m = self.db.message(id)?;
                ensure!(m.has(DRAFT), "草稿已经变化，请刷新");
                if let Some(d) = self
                    .drafts
                    .iter()
                    .find(|v| v.gmail_version == m.uid)
                    .cloned()
                {
                    self.compose(d, cx)?;
                } else {
                    let mut d = Draft {
                        styles: mailgull::rich::Styles::from_alternative(&m.text, &m.html),
                        to: m.to,
                        cc: m.cc,
                        bcc: m.bcc,
                        body: m.text,
                        subject: m.subject,
                        references: m.references,
                        rich: !m.html.is_empty(),
                        ..Draft::blank()
                    };
                    if !m.uid.starts_with("local:") {
                        if self.gmail() {
                            d.gmail_version = m.uid;
                        }
                        d.thread = m.thread;
                    }
                    if let Some(reference) = m.headers.get("in-reply-to") {
                        d.in_reply_to = reference.trim_matches(['<', '>']).to_owned();
                    }
                    for slot in 0..m.parts.len() {
                        d.files.push(self.message_file(id, slot)?);
                    }
                    self.compose(d, cx)?;
                    self.persist_draft(cx)?;
                    if !m.html.is_empty() {
                        self.toast("已载入正文和可识别的基本格式，请检查排版", false, None, cx);
                    }
                }
            }
            Act::SyncDraft => {
                ensure!(self.gmail(), "请先连接 Gmail");
                ensure!(self.uploading.is_none(), "另一封草稿正在同步");
                self.persist_draft(cx)?;
                let draft = self.draft.clone().context("请先打开草稿")?;
                ensure!(!draft.is_empty(), "请填写草稿");
                let account = self.account().to_owned();
                let tx = self.tx.clone();
                self.uploading = Some(draft.id.clone());
                std::thread::spawn(move || {
                    let work = || -> Result<_> {
                        let db = runtime::open_account(&account)?;
                        let (id, version) = gmail::save_remote_draft(
                            &mut oauth::Access::new(&db.settings()?),
                            &draft,
                            &account,
                        )?;
                        db.link_draft(&draft.id, &id, &version)?;
                        Ok((id, version))
                    };
                    let result = work().map_err(|e| e.to_string());
                    runtime::report(&tx, &account, Event::DraftResult(draft.id, result));
                });
            }
            Act::UnlinkDraft => {
                ensure!(self.uploading.is_none(), "正在同步草稿");
                self.persist_draft(cx)?;
                if let Some(d) = self.draft.as_mut() {
                    if !d.is_empty() {
                        self.db.link_draft(&d.id, "", "")?;
                    }
                    d.gmail_id.clear();
                    d.gmail_version.clear();
                    self.drafts = self.db.drafts()?;
                }
                self.toast("本机草稿已独立保存，Gmail 原稿未更改", false, None, cx);
            }
            Act::SaveDraft => {
                self.persist_draft(cx)?;
                let saved = self.draft.take().is_some_and(|d| !d.is_empty());
                self.popup = None;
                self.focus("root");
                self.stop_ai(cx);
                if saved {
                    self.toast("草稿已保存在本机", false, None, cx);
                }
                self.submit(self.page.offset);
            }
            Act::ConfirmDiscard(id) => {
                ensure!(
                    self.drafts.iter().any(|d| d.id == id)
                        || self.draft.as_ref().is_some_and(|d| d.id == id),
                    "草稿不存在"
                );
                self.discarding_draft = id;
                self.popup = Some(Popup::DiscardDraft);
                self.focus("root");
            }
            Act::Discard => {
                ensure!(self.uploading.is_none(), "正在同步草稿，请稍候再丢弃");
                if self.popup == Some(Popup::DiscardDraft)
                    && self
                        .draft
                        .as_ref()
                        .is_none_or(|d| d.id != self.discarding_draft)
                {
                    // A different draft can be minimized. Leave that editor intact.
                    let target = self
                        .drafts
                        .iter()
                        .find(|d| d.id == self.discarding_draft)
                        .context("草稿不存在")?;
                    self.db.discard_draft(&target.id)?;
                    mailgull::draft_files::release(&self.db, target);
                    self.drafts = self.db.drafts()?;
                    self.popup = None;
                    self.submit(self.page.offset);
                    return Ok(());
                }
                if let Some(d) = self.draft.as_ref() {
                    self.db.discard_draft(&d.id)?;
                    mailgull::draft_files::release(&self.db, d);
                    self.draft = None;
                }
                self.dirty = false;
                self.drafts = self.db.drafts()?;
                self.popup = None;
                self.focus("root");
                self.stop_ai(cx);
                self.submit(self.page.offset);
            }
            Act::Minimize => {
                self.persist_draft(cx)?;
                self.minimized = true;
                self.popup = None;
                self.focus("root");
            }
            Act::Restore => {
                self.minimized = false;
                self.focus("body");
            }
            Act::ResizeDraft => self.expanded_draft = !self.expanded_draft,
            Act::Send(timed) => {
                let due = if timed {
                    query::user_datetime(&self.get("date", cx))?
                } else {
                    now() + self.settings.undo as i64
                };
                self.schedule(due, cx)?;
            }
            Act::UndoSend(id) => {
                let mut d = outbox::cancel(&self.db, id)?;
                if self.draft.as_ref().is_some_and(|old| old.id == d.id) {
                    d.id = unique();
                }
                self.banner = None;
                self.compose(d, cx)?;
                self.refresh_lists()?;
            }
            Act::Retry(id) => {
                outbox::retry(&self.db, id)?;
                self.refresh_lists()?;
            }
            Act::Verify(id) => self.launch(move |db| {
                let settings = db.settings()?;
                let sent = if settings.mail.is_some() {
                    mail::check_uncertain(&db, id)?
                } else {
                    outbox::check_uncertain(&db, &mut oauth::Access::new(&settings), id)?
                };
                Ok(Event::Preferences(
                    if sent {
                        "已在已发送中找到该邮件"
                    } else {
                        "未找到，请核对后再重试"
                    }
                    .into(),
                ))
            }),
            Act::Format(mark) => {
                self.editors["body"].update(cx, |editor, cx| editor.format(mark, cx));
                self.focus("body");
                if let Some(d) = &mut self.draft {
                    d.rich = true;
                }
            }
            Act::Attach => {
                let draft = self.draft.as_ref().context("请先打开撰写面板")?.id.clone();
                self.file_panel(
                    w,
                    cx,
                    native::pick("添加附件", false),
                    move |app, files, w, cx| {
                        if !files.is_empty() && app.draft.as_ref().is_some_and(|d| d.id == draft) {
                            app.execute(Act::AddFiles(files), w, cx)?;
                        }
                        Ok(())
                    },
                );
            }
            Act::AddFiles(files) => {
                let d = self.draft.as_mut().context("请先打开撰写面板")?;
                let copies = mailgull::draft_files::stage(&self.db, d, &files)?;
                if !copies.is_empty() {
                    d.files.extend(copies);
                    self.dirty = true;
                    self.persist_draft(cx)?;
                }
            }
            Act::PreviewFile(index) => {
                let file = self
                    .draft
                    .as_ref()
                    .and_then(|d| d.files.get(index))
                    .context("附件不可用")?;
                ensure!(file.is_file(), "附件文件已移动或损坏");
                native::preview(file);
            }
            Act::Detach(index) => {
                let d = self.draft.as_mut().context("请先打开撰写面板")?;
                ensure!(
                    self.uploading.as_ref() != Some(&d.id),
                    "正在同步草稿，请稍候再移除附件"
                );
                ensure!(index < d.files.len(), "附件不可用");
                let id = d.id.clone();
                let removed = d.files.remove(index);
                self.dirty = true;
                self.persist_draft(cx)?;
                mailgull::draft_files::release_one(&self.db, &id, &removed);
            }
            Act::PreviewDraft => {
                let editor = self.editors["body"].read(cx);
                let html = if editor.rich {
                    editor.styles.html(&editor.value)
                } else {
                    format!("<pre>{}</pre>", markup::escape(&editor.value))
                };
                native::html("发件预览", &markup::safe_html(&html, &BTreeMap::new()));
            }
            Act::Contact(key, email) => {
                let to = self.get(key, cx);
                let prefix = to
                    .rsplit_once([',', '，', ';'])
                    .map_or(String::new(), |(a, _)| format!("{a}, "));
                self.set(key, format!("{prefix}{email}"), cx);
                self.focus("subject");
                self.edited(key, cx);
            }
            Act::SetSchedule(delta) => self.schedule(now() + delta, cx)?,
            Act::Snooze(delta) => {
                let ts = if delta == 0 {
                    query::user_datetime(&self.get("date", cx))?
                } else {
                    now() + delta
                };
                let mut d = Delta::new(&["SNOOZED"], &["INBOX", "MUTED"]);
                d.snooze = Some(ts);
                self.apply(d, true, cx)?;
                self.toast(
                    &format!("{} 回到收件箱", time_label(ts, true)),
                    false,
                    None,
                    cx,
                );
            }
            Act::ReadHtml(id) => {
                let m = self.db.message(id)?;
                let mut images = BTreeMap::new();
                let mut total = 0;
                for (i, p) in m.parts.iter().enumerate() {
                    if !p.cid.is_empty()
                        && matches!(
                            p.mime.as_str(),
                            "image/png" | "image/jpeg" | "image/gif" | "image/webp"
                        )
                        && total + p.size < 8 << 20
                    {
                        let bytes = self.db.attachment(id, i)?;
                        total += bytes.len();
                        images.insert(
                            p.cid.clone(),
                            format!("data:{};base64,{}", p.mime, STANDARD.encode(bytes)),
                        );
                    }
                }
                native::html(&m.subject, &markup::safe_html(&m.html, &images));
            }
            Act::TogglePlain(id) => {
                if !self.reader.plain_mode.remove(&id) {
                    self.reader.plain_mode.insert(id);
                }
            }
            Act::RemoteImages(id, allow) => {
                if allow {
                    self.reader.block_remote.remove(&id);
                    self.reader.allow_remote.insert(id);
                } else {
                    self.reader.allow_remote.remove(&id);
                    self.reader.block_remote.insert(id);
                }
            }
            Act::TrustSender(sender) => {
                let addr = email(&sender).to_ascii_lowercase();
                if !addr.is_empty()
                    && !self
                        .settings
                        .trusted_senders
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case(&addr))
                {
                    self.settings.trusted_senders.push(addr.clone());
                    self.settings = self.db.save_local_preferences(&self.settings)?;
                    self.toast(&format!("已信任 {addr} 的远程图片"), false, None, cx);
                }
            }
            Act::CopyBody(id) => {
                if let Some(m) = self.reader.messages.iter().find(|m| m.id == id) {
                    let clean = markup::clean_plain(&m.text, &m.html);
                    cx.write_to_clipboard(ClipboardItem::new_string(clean));
                    self.toast("已复制", false, None, cx);
                }
            }
            Act::Details(id) => {
                if !self.reader.details.remove(&id) {
                    self.reader.details.insert(id);
                }
            }
            Act::ToggleMsg(id) => {
                if !self.reader.expanded.remove(&id) {
                    self.reader.expanded.insert(id);
                }
            }
            Act::Quote(id) => {
                if !self.reader.quotes.remove(&id) {
                    self.reader.quotes.insert(id);
                }
            }
            Act::MoreFiles => self.show_files = !self.show_files,
            Act::File(id, slot, false) => native::preview(&self.message_file(id, slot)?),
            Act::File(id, slot, true) => {
                let m = self.db.message(id)?;
                let name = mime::safe_name(&m.parts.get(slot).context("附件不可用")?.name);
                self.file_panel(w, cx, native::save(name), move |app, path, _, cx| {
                    if let Some(path) = path {
                        native::write_attachment(&path, &app.db.attachment(id, slot)?)?;
                        app.toast("附件已保存", false, None, cx);
                    }
                    Ok(())
                });
            }
            Act::ToggleSplit => {
                self.settings.split = !self.settings.split;
                self.settings = self.db.save_local_preferences(&self.settings)?;
            }
            Act::SaveConfig => {
                self.update_settings(cx)?;
                self.toast("本机设置已保存", false, None, cx);
            }
            Act::ToggleSetting(k) => {
                match k {
                    "menu-status" => {
                        return self.set_menu_bar(
                            self.directory.icons,
                            !self.directory.menu_status,
                            w,
                            cx,
                        );
                    }
                    "cc" => {
                        self.show_cc = !self.show_cc;
                        return Ok(());
                    }
                    "rich" => {
                        if let Some(d) = &mut self.draft {
                            d.rich = !d.rich;
                            self.editors["body"].update(cx, |e, cx| {
                                e.rich = d.rich;
                                cx.notify();
                            });
                        }
                        self.persist_draft(cx)?;
                        return Ok(());
                    }
                    "auto-dark" => {
                        self.settings.auto_dark = !self.settings.auto_dark;
                        if !self.settings.auto_dark {
                            self.settings.dark = self.system_dark;
                        }
                        self.sync_editor_theme(cx);
                    }
                    "dark" => {
                        let next = !self.dark();
                        self.settings.auto_dark = false;
                        self.settings.dark = next;
                        self.sync_editor_theme(cx);
                    }
                    "dense" => self.settings.compact = !self.settings.compact,
                    "split" => self.settings.split = !self.settings.split,
                    "notify" => self.settings.notifications = !self.settings.notifications,
                    "block_remote" => {
                        self.settings.block_remote_images = !self.settings.block_remote_images;
                        self.reader.allow_remote.clear();
                        self.reader.block_remote.clear();
                    }
                    "stream" => {
                        self.settings.disable_stream = !self.settings.disable_stream;
                        return Ok(());
                    }
                    "auto-update" => {
                        self.settings.disable_auto_update = !self.settings.disable_auto_update;
                    }
                    "local" => {
                        self.local_confirm = !self.local_confirm;
                        return Ok(());
                    }
                    "model-more" => {
                        self.model_more = !self.model_more;
                        return Ok(());
                    }
                    "advanced-more" => {
                        self.advanced_more = !self.advanced_more;
                        return Ok(());
                    }
                    "advanced-unread" => {
                        let value = query::forms::toggle(&self.get("contains", cx), "is:unread")?;
                        self.set("contains", value, cx);
                        return Ok(());
                    }
                    "has-file" => {
                        self.include_attachment = !self.include_attachment;
                        return Ok(());
                    }
                    "include-hidden" => {
                        self.include_hidden = !self.include_hidden;
                        return Ok(());
                    }
                    "smaller" => {
                        self.smaller = !self.smaller;
                        return Ok(());
                    }
                    "undo" => {
                        self.undo_seconds = match self.undo_seconds {
                            5 => 10,
                            10 => 20,
                            20 => 30,
                            _ => 5,
                        }
                    }
                    "away" => {
                        self.away_form.enable_auto_reply = !self.away_form.enable_auto_reply;
                        return Ok(());
                    }
                    "away-contacts" => {
                        self.away_form.restrict_to_contacts = !self.away_form.restrict_to_contacts;
                        return Ok(());
                    }
                    "away-domain" => {
                        self.away_form.restrict_to_domain = !self.away_form.restrict_to_domain;
                        return Ok(());
                    }
                    _ => {}
                }
                self.settings.undo = self.undo_seconds;
                self.settings = self.db.save_local_preferences(&self.settings)?;
            }
            Act::ForgetKey => {
                native::delete_secret(&ai::key(self.account(), &self.settings.model_url))?;
                self.set("key", "", cx);
                self.settings.model_key_saved = false;
                self.settings = self.db.save_local_preferences(&self.settings)?;
                self.toast("已移除当前模型服务的本机密钥", false, None, cx);
            }
            Act::CheckUpdate => self.start_update_check(true, cx),
            Act::InstallUpdate => self.start_update_install()?,
            Act::OpenRelease => {
                let url = self
                    .update
                    .available
                    .as_ref()
                    .map_or("https://github.com/imal1/MailGull/releases", |r| {
                        r.html_url.as_str()
                    });
                native::open_https(url)?;
            }
            Act::Models => {
                let base = self.get("endpoint", cx);
                let key = self.get("key", cx);
                let account = self.account().to_owned();
                native::validate_local(base.trim())?;
                let saved = self.settings.model_key_saved && self.settings.model_url == base.trim();
                self.launch(move |_| {
                    let key = if key.is_empty() && saved {
                        native::secret(&ai::key(&account, &base))?.unwrap_or_default()
                    } else {
                        key
                    };
                    Ok(Event::Candidates(ai::models(base.trim(), &key)?))
                });
            }
            Act::PickModel(model) => {
                self.set("model", model, cx);
                self.local_confirm = false;
                self.models.clear();
            }
            Act::RuleAction(name, add) => {
                let restrict = self.gmail() && add && bits::label(&name.to_lowercase()) == USER;
                if add {
                    self.filter_changes.remove.retain(|s| s != &name);
                } else {
                    self.filter_changes.add.retain(|s| s != &name);
                }
                let target = if add {
                    &mut self.filter_changes.add
                } else {
                    &mut self.filter_changes.remove
                };
                if target.contains(&name) {
                    target.retain(|s| s != &name);
                } else {
                    if restrict {
                        target.retain(|s| bits::label(&s.to_lowercase()) != USER);
                    }
                    target.push(name);
                }
            }
            Act::SaveRule => {
                let q = self.get("rule", cx);
                ensure!(!q.trim().is_empty(), "请填写筛选条件");
                // Match against an empty store to validate operands without
                // reading, mutating or filtering the user's current messages.
                mailgull::search::Index::default().matching_ids(&Store::memory()?, &q)?;
                ensure!(
                    !self.filter_changes.add.is_empty() || !self.filter_changes.remove.is_empty(),
                    "请选择至少一个执行动作"
                );
                let mut rule = Rule {
                    id: unique(),
                    query: q,
                    changes: self.filter_changes.clone(),
                    ..Rule::default()
                };
                let remote = self.gmail();
                self.popup = None;
                self.launch(move |db| {
                    let s = db.settings()?;
                    if remote {
                        rule.id = gmail::create_rule(&mut oauth::Access::new(&s), &rule)?;
                    }
                    db.edit_settings(|current| {
                        current.filters.retain(|f| f.id != rule.id);
                        current.filters.push(rule);
                    })?;
                    Ok(Event::Preferences("已建立过滤规则".into()))
                });
            }
            Act::ConfirmRemoveRule(id) => {
                ensure!(
                    self.settings.filters.iter().any(|f| f.id == id),
                    "过滤器已移除"
                );
                self.removing_rule = id;
                self.popup = Some(Popup::RemoveRule);
                self.focus("root");
            }
            Act::RemoveRule(id) => {
                ensure!(
                    self.popup == Some(Popup::RemoveRule) && id == self.removing_rule,
                    "请先确认要移除的过滤器"
                );
                self.popup = None;
                let remote = self.gmail();
                self.launch(move |db| {
                    let s = db.settings()?;
                    if remote {
                        gmail::delete_rule(&mut oauth::Access::new(&s), &id)?;
                    }
                    db.edit_settings(|current| current.filters.retain(|r| r.id != id))?;
                    Ok(Event::Preferences("已移除过滤规则".into()))
                });
            }
            Act::Vacation => {
                ensure!(self.gmail(), "自动回复需要 Gmail 账号");
                let mut reply = self.away_form.clone();
                let body = self.get("vacation", cx);
                if reply.body() != body {
                    reply.response_body_html.clear();
                    reply.response_body_plain_text = body;
                }
                reply.response_subject = self.get("vacation_title", cx);
                reply.start_time =
                    Vacation::edit_time(&self.get("vac_start", cx), &reply.start_time)?;
                reply.end_time = Vacation::edit_time(&self.get("vac_end", cx), &reply.end_time)?;
                self.settings = outbox::save_vacation(&self.db, reply)?;
                self.away_form = self.settings.vacation.clone();
                self.toast("自动回复设置已加入同步队列", false, None, cx);
            }
            Act::Ask(task) => {
                if self.popup == Some(Popup::Writing) {
                    self.popup = None;
                    self.focus("body");
                } else if self.popup == Some(Popup::More) {
                    self.popup = None;
                }
                self.ask(task, cx)?;
            }
            Act::AskMessage(task, id) => self.ask_for(task, Some(id), cx)?,
            Act::ToggleTranslation => self.ai.hidden = !self.ai.hidden,
            Act::PickReply(i) => {
                let draft = self.ai.replies.get(i).context("这条建议已失效")?.clone();
                ensure!(self.ai.action == Some(Assist::Reply), "回复已过期");
                self.ai.output = draft;
                self.execute(Act::UseAi, w, cx)?;
            }
            Act::HideAi | Act::StopAi => self.stop_ai(cx),
            Act::UseAi => {
                ensure!(!self.ai.loading && !self.ai.error, "请等待生成完成");
                let content = self.ai.output.clone();
                match self.ai.action {
                    Some(Assist::Reply) => {
                        let m = self.reader.messages.last().context("请选择要回复的邮件")?;
                        let mut d = mime::response(m, &self.settings, false, false);
                        d.body = format!("{content}\n{}", d.body);
                        self.compose(d, cx)?;
                        self.edited("body", cx);
                    }
                    Some(Assist::Complete) => {
                        self.editors["body"].update(cx, |e, cx| e.insert(&content, cx));
                        self.focus("body");
                    }
                    Some(a) if a.edits() => {
                        self.editors["body"].update(cx, |e, cx| e.apply_revision(&content, cx));
                        self.focus("body");
                    }
                    _ => {}
                }
                self.stop_ai(cx);
            }
            Act::Done(id) => {
                if self.done.remove(&id) {
                    self.db
                        .conn
                        .execute("DELETE FROM ai_done WHERE item=?", [id.to_string()])?;
                } else {
                    self.done.insert(id);
                    self.db
                        .conn
                        .execute("INSERT OR IGNORE INTO ai_done VALUES(?)", [id.to_string()])?;
                }
            }
            Act::ManageSubscription(id) => {
                let m = self.db.message(id)?;
                let header = m
                    .headers
                    .get("list-unsubscribe")
                    .context("未找到退订信息")?;
                self.unsubscribe = Some(mime::Unsubscribe::parse(header)?);
                self.popup = Some(Popup::Unsubscribe);
                self.focus("root");
            }
            Act::Unsubscribe(mail) => {
                let request = self.unsubscribe.take().context("请重新选择订阅")?;
                if mail {
                    ensure!(mime::validate_address(&request.address), "请核实退订地址");
                    self.compose(
                        Draft {
                            to: request.address,
                            subject: request.subject,
                            body: request.body,
                            ..Draft::blank()
                        },
                        cx,
                    )?;
                } else {
                    ensure!(!request.https.is_empty(), "未提供退订链接");
                    cx.write_to_clipboard(ClipboardItem::new_string(request.https));
                    self.popup = None;
                    self.toast("退订链接已复制，没有向外发送请求", false, None, cx);
                }
            }
            Act::AmpToggle(i) => {
                if let Some(f) = self.reader.amp.fields.get_mut(i) {
                    f.value = if f.value.is_empty() {
                        "yes".into()
                    } else {
                        String::new()
                    };
                }
            }
            Act::AmpSelect(i) => {
                if let Some(f) = self.reader.amp.fields.get_mut(i) {
                    f.cycle();
                }
            }
            Act::AmpSlide(next) => {
                let amp = &mut self.reader.amp;
                let n = amp.slides.len();
                if n > 0 {
                    amp.slide = (amp.slide + if next { 1 } else { n - 1 }) % n;
                }
            }
            Act::AmpCheck => {
                for (i, field) in self.reader.amp.fields.iter_mut().enumerate() {
                    if !matches!(field.kind.as_str(), "checkbox" | "select" | "radio") {
                        field.value = self
                            .editors
                            .get(&format!("amp_{i}"))
                            .context("表单已更新，请重新打开邮件")?
                            .read(cx)
                            .value
                            .clone();
                    }
                }
                self.reader.amp.validate().map_err(anyhow::Error::msg)?;
                self.toast("本地校验通过，表单未外发", false, None, cx);
            }
            Act::AmpPanel(i) => {
                if !self.reader.panels.remove(&i) {
                    self.reader.panels.insert(i);
                }
            }
            Act::Reminder(key, due) => {
                let enabled = self.db.toggle_reminder(&key, due)?;
                runtime::remind(self.account(), &key, enabled.then_some(due));
                self.toast(
                    if enabled {
                        "已请求本机提醒，请确保系统通知已开启"
                    } else {
                        "已取消提醒"
                    },
                    false,
                    None,
                    cx,
                );
            }
            Act::ClearHistory => {
                self.db.conn.execute("DELETE FROM queries", [])?;
                self.hints = false;
                self.toast("已清除本机搜索历史", false, None, cx);
            }
            Act::Copy(value) => {
                cx.write_to_clipboard(ClipboardItem::new_string(value));
                self.toast("已复制", false, None, cx);
            }
            Act::CopyAi => self.execute(Act::Copy(self.ai.output.clone()), w, cx)?,
            Act::AcceptCard(index) => {
                ensure!(
                    self.ai.action == Some(Assist::Card) && !self.ai.loading && !self.ai.error,
                    "卡片建议已过期"
                );
                let id = *self.ai.sources.first().context("缺少原邮件")?;
                ensure!(
                    self.reader.messages.last().is_some_and(|m| m.id == id),
                    "原邮件已变化"
                );
                let card = self.ai.cards.get(index).context("卡片建议不可用")?.clone();
                self.db.accept_card(id, card)?;
                self.stop_ai(cx);
                self.set_messages(self.visible_thread(self.reader.tid)?, cx);
                self.toast("卡片已保存在本机", false, None, cx);
            }
            Act::PreviewCard(key) => {
                let (id, _) = self.db.latest_card(&key)?.context("找不到对应邮件")?;
                self.execute(Act::OpenMsg(id), w, cx)?;
            }
        }
        Ok(())
    }
    pub(super) fn keyboard(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let q = self.editors["q"].read(cx).focus.is_focused(w);
        let editing = self
            .editors
            .values()
            .any(|e| e.read(cx).focus.is_focused(w));
        if self
            .editors
            .values()
            .any(|e| e.read(cx).focus.is_focused(w) && e.read(cx).composing())
        {
            return;
        }
        let action = match key {
            "escape" if self.popup == Some(Popup::Server) && self.server.options.is_some() => {
                Act::Server(account::Action::DismissOptions)
            }
            "escape" if self.popup.is_none() && self.ai.action.is_some() => Act::HideAi,
            "escape" => Act::Close,
            "tab" if self.popup == Some(Popup::Server) => {
                self.server_tab(mods.shift, w, cx);
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            "enter" | "return" if self.popup == Some(Popup::Server) => {
                if !mods.platform {
                    return;
                }
                Act::Server(account::Action::Submit)
            }
            "tab"
                if !mods.shift
                    && self.editors["body"].read(cx).focus.is_focused(w)
                    && self.editors["body"].read(cx).suggesting() =>
            {
                Act::UseAi
            }
            "enter" | "return"
                if mods.platform
                    && self.popup.is_none()
                    && self.draft.is_some()
                    && !self.minimized
                    && ["to", "cc", "bcc", "subject", "body"]
                        .iter()
                        .any(|k| self.editors[*k].read(cx).focus.is_focused(w)) =>
            {
                Act::Send(false)
            }
            "up" | "down" if q && self.hints => {
                let n = self.hints_for_query().len() + self.hint_threads().len();
                if n > 0 {
                    self.hint_idx = Some(if key == "down" {
                        self.hint_idx.map_or(0, |i| (i + 1) % n)
                    } else {
                        self.hint_idx.map_or(n - 1, |i| (i + n - 1) % n)
                    });
                    cx.notify();
                    w.prevent_default();
                    cx.stop_propagation();
                }
                return;
            }
            "enter" | "return" if q => {
                if let Some(index) = self.hint_idx
                    && self.hints
                {
                    let items = self.hints_for_query();
                    if let Some((_, v)) = items.get(index) {
                        Act::ChooseQuery(v.clone())
                    } else if let Some(row) = self.hint_threads().get(index - items.len()) {
                        Act::OpenHint(row.tid)
                    } else {
                        Act::Search
                    }
                } else {
                    Act::Search
                }
            }
            "enter" | "return" if self.popup == Some(Popup::Smart) => Act::SmartQuery(None),
            "enter" | "return" if self.popup == Some(Popup::RuleMatch) => Act::RuleFromForm,
            "enter" | "return" if self.popup == Some(Popup::Advanced) => Act::Advanced,
            "enter" | "return" if self.popup == Some(Popup::LabelEdit) => Act::SaveLabel,
            "tab" if editing && self.draft.is_some() => {
                let order = if self.show_cc {
                    vec!["to", "cc", "bcc", "subject", "body"]
                } else {
                    vec!["to", "subject", "body"]
                };
                if let Some(n) = order
                    .iter()
                    .position(|k| self.editors[*k].read(cx).focus.is_focused(w))
                {
                    let step = if mods.shift { order.len() - 1 } else { 1 };
                    self.focus(order[(n + step) % order.len()]);
                    cx.notify();
                    cx.stop_propagation();
                    w.prevent_default();
                }
                return;
            }
            _ if editing
                || mods.platform
                || mods.control
                || mods.alt
                || self.popup.is_some()
                || self.draft.is_some() && !self.minimized =>
            {
                return;
            }
            "/" => {
                self.focus("q");
                self.hints = true;
                cx.notify();
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
            "c" => Act::Compose,
            _ if self.screen != Screen::Mail => return,
            "r" if self.reading() => Act::Reply(false, false),
            "a" if self.reading() => Act::Reply(true, false),
            "f" if self.reading() => Act::Reply(false, true),
            "j" | "k" if self.reading() => Act::Page(key == "j"),
            "j" | "down" | "k" | "up" if !self.reading() && !self.page.rows.is_empty() => {
                self.keyboard_cursor = true;
                if matches!(key, "j" | "down") {
                    self.cursor = (self.cursor + 1).min(self.page.rows.len() - 1);
                } else {
                    self.cursor = self.cursor.saturating_sub(1);
                }
                self.scroll
                    .scroll_to_item(self.cursor, ScrollStrategy::Nearest);
                cx.notify();
                cx.stop_propagation();
                return;
            }
            "enter" | "o" if !self.reading() && self.cursor < self.page.rows.len() => {
                Act::Open(self.page.rows[self.cursor].tid)
            }
            "x" if !self.reading() && self.cursor < self.page.rows.len() => {
                Act::Select(self.page.rows[self.cursor].tid)
            }
            "s" if self.reading() && !self.reader.messages.is_empty() => {
                Act::Star(self.reader.messages.last().unwrap().id, 0)
            }
            "s" if self.cursor < self.page.rows.len() => Act::Star(
                self.page.rows[self.cursor].star_id,
                self.page.rows[self.cursor].star,
            ),
            "e" => Act::Mark("archive".into()),
            "#" | "delete" if self.reading() || !self.selection.is_empty() => {
                Act::Mark("trash".into())
            }
            "u" if self.reading() => Act::Back,
            "?" => Act::Toggle(Popup::Help),
            _ => return,
        };
        self.perform(action, w, cx);
        cx.stop_propagation();
        w.prevent_default();
    }
}
