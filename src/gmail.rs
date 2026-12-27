use crate::{mime, model::*, native, oauth::Access, store::Store};
use anyhow::{Context, Result, bail, ensure};
use base64::{
    Engine,
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub struct Reply {
    pub code: i32,
    pub data: Value,
}
impl Reply {
    pub fn require(self) -> Result<Value> {
        ensure!(
            (200..300).contains(&self.code),
            "Gmail 请求失败（HTTP {}）",
            self.code
        );
        Ok(self.data)
    }
}
pub trait Api {
    fn prepare_send(&mut self) -> Result<()> {
        Ok(())
    }
    fn call(&mut self, method: &str, path: &str, data: Option<&Value>) -> Result<Reply>;
    fn get(&mut self, path: &str) -> Result<Value> {
        self.call("GET", path, None)?.require()
    }
}
impl Api for Access {
    fn prepare_send(&mut self) -> Result<()> {
        self.token()?;
        Ok(())
    }
    fn call(&mut self, method: &str, path: &str, data: Option<&Value>) -> Result<Reply> {
        let url = format!("https://gmail.googleapis.com/gmail/v1/users/me/{path}");
        let body = match data {
            Some(d) => serde_json::to_vec(d)?,
            None => Vec::new(),
        };
        for attempt in 0..4 {
            let resp =
                native::request(method, &url, self.token()?, "application/json", &body, None)?;
            if resp.status == 401 && attempt == 0 {
                self.expire();
                continue;
            }
            if method == "GET" && matches!(resp.status, 429 | 500 | 502 | 503 | 504) && attempt < 3
            {
                std::thread::sleep(std::time::Duration::from_millis(500 << attempt));
                continue;
            }
            let data = if resp.bytes.is_empty() || !(200..300).contains(&resp.status) {
                Value::Null
            } else {
                serde_json::from_slice(&resp.bytes)?
            };
            return Ok(Reply {
                data,
                code: resp.status,
            });
        }
        bail!("Gmail 连接重试次数已用完")
    }
}
fn entries<'a>(data: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    data[key].as_array().into_iter().flatten()
}
pub fn segment(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}
fn next(v: &Value, visited: &mut BTreeSet<String>) -> Result<Option<String>> {
    let Some(value) = v.get("nextPageToken") else {
        return Ok(None);
    };
    let token = value.as_str().context("Gmail 分页标识格式异常")?;
    if token.is_empty() {
        return Ok(None);
    }
    ensure!(visited.insert(token.to_owned()), "Gmail 分页标识重复");
    Ok(Some(token.to_owned()))
}
fn with_token(base: &str, token: &Option<String>) -> String {
    match token {
        Some(p) => format!("{base}&pageToken={}", segment(p)),
        None => base.to_owned(),
    }
}
fn labels(v: &Value) -> Vec<String> {
    entries(v, "labelIds")
        .filter_map(|v| v.as_str().map(String::from))
        .collect()
}

fn decode_rule(v: &Value) -> Option<Rule> {
    let criteria = &v["criteria"];
    let action = &v["action"];
    let strings = |key: &str| {
        entries(action, key)
            .filter_map(|s| s.as_str().map(String::from))
            .collect()
    };
    let mut terms = vec![];
    for field in ["from", "to", "subject"] {
        if let Some(value) = criteria[field].as_str().filter(|s| !s.is_empty()) {
            terms.push(format!("{field}:\"{}\"", value.replace('"', "\\\"")));
        }
    }
    if let Some(q) = criteria["query"].as_str() {
        terms.push(q.to_owned());
    }
    if let Some(q) = criteria["negatedQuery"].as_str() {
        terms.push(format!("-({q})"));
    }
    for (key, name) in [
        ("hasAttachment", "has:attachment"),
        ("excludeChats", "-is:chat"),
    ] {
        if criteria[key] == true {
            terms.push(name.into());
        }
    }
    if let Some(size) = criteria["size"].as_i64() {
        let op = if criteria["sizeComparison"] == "smaller" {
            "smaller"
        } else {
            "larger"
        };
        terms.push(format!("{op}:{size}"));
    }
    Some(Rule {
        id: v["id"].as_str()?.to_owned(),
        query: terms.join(" "),
        changes: Delta {
            add: strings("addLabelIds"),
            remove: strings("removeLabelIds"),
            ..Delta::default()
        },
        forward: action["forward"].as_str().unwrap_or("").to_owned(),
    })
}

pub fn load_preferences(db: &Store, api: &mut impl Api) -> Result<()> {
    let before = db.settings()?;
    let labels_version = db.get("label_revision")?;
    let list = api.get("labels")?;
    ensure!(
        list["labels"]
            .as_array()
            .is_some_and(|labels| !labels.is_empty()
                && labels.iter().all(|item| item["id"]
                    .as_str()
                    .is_some_and(|id| !id.is_empty() && !id.starts_with("local:"))
                    && item["name"].as_str().is_some_and(|name| !name.is_empty())
                    && matches!(item["type"].as_str(), Some("user" | "system")))),
        "标签响应格式错误，本机标签未更改"
    );
    let aliases = api
        .get("settings/sendAs")
        .ok()
        .filter(|v| v["sendAs"].is_array());
    let rules = api
        .get("settings/filters")
        .ok()
        .filter(|v| v.is_object() && v.get("filter").is_none_or(Value::is_array));
    let vacation = api
        .get("settings/vacation")
        .ok()
        .filter(Value::is_object)
        .and_then(|v| serde_json::from_value::<Vacation>(v).ok());
    // labels.list does not normally include a color. Resolve a bounded
    // number of label details per preferences sync so large accounts can
    // start downloading their mail promptly. Keep cached colors on failure.
    let stamps: BTreeMap<String, i64> = db
        .get("label_color_checked")?
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let mut checked = BTreeMap::new();
    let mut labels = BTreeMap::new();
    let mut budget = 8;
    let at = now();
    for item in entries(&list, "labels").filter(|v| v["type"] == "user") {
        let id = item["id"].as_str().context("缺少标签编号")?;
        let name = item["name"].as_str().context("缺少标签名称")?;
        let mut timestamp = stamps.get(id).copied().unwrap_or_default();
        let mut color = item["color"]["backgroundColor"].as_str().map(str::to_owned);
        if color.is_some() {
            timestamp = at;
        } else if budget > 0 && timestamp < at - 86400 {
            budget -= 1;
            match api.get(&format!("labels/{}?fields=id,color", segment(id))) {
                Ok(detail) if detail["id"].as_str() == Some(id) => {
                    color = Some(
                        detail["color"]["backgroundColor"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned(),
                    );
                    timestamp = at;
                }
                Err(e) if e.is::<native::TransportFailure>() => budget = 0,
                _ => {}
            }
        }
        checked.insert(id, timestamp);
        let color = color.unwrap_or_else(|| db.label_color(id).unwrap_or_default());
        ensure!(
            labels.insert(id, (name, color)).is_none(),
            "重复的 Gmail 标签编号"
        );
    }
    db.transaction(|db| {
        if db.get("label_revision")? == labels_version {
            db.conn
                .execute("DELETE FROM label_defs WHERE uid NOT LIKE 'local:%'", [])?;
            for (id, (name, color)) in labels {
                db.conn.execute(
                    "INSERT INTO label_defs VALUES(?,?,?)",
                    params![id, name, color],
                )?;
            }
            db.set("label_color_checked", &serde_json::to_string(&checked)?)?;
        }
        let pending = db.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM work WHERE kind='vacation')",
            [],
            |r| r.get::<_, bool>(0),
        )?;
        db.edit_settings(|settings| {
            if let Some(aliases) = aliases {
                settings.aliases = entries(&aliases, "sendAs")
                    .filter(|item| {
                        item["verificationStatus"] == "accepted" || item["isPrimary"] == true
                    })
                    .filter_map(|a| a["sendAsEmail"].as_str().map(String::from))
                    .collect();
            }
            if let Some(rules) = rules
                && settings.filters == before.filters
            {
                settings.filters = entries(&rules, "filter").filter_map(decode_rule).collect();
            }
            if let Some(v) = vacation
                && !pending
                && settings.vacation == before.vacation
            {
                settings.vacation = v;
            }
        })?;
        Ok(())
    })
}
fn fetch(db: &Store, api: &mut impl Api, uid: &str, check_only: bool) -> Result<bool> {
    let exists: Option<i64> = db
        .conn
        .query_row("SELECT id FROM mail WHERE uid=?", [uid], |r| r.get(0))
        .optional()?;
    let format = if check_only && exists.is_some() {
        "minimal"
    } else {
        "raw"
    };
    let resp = api.call(
        "GET",
        &format!("messages/{}?format={format}", segment(uid)),
        None,
    )?;
    if resp.code == 404 {
        db.remove(uid)?;
        return Ok(false);
    }
    let v = resp.require()?;
    ensure!(v["id"].as_str() == Some(uid), "Gmail 邮件编号不匹配");
    ensure!(
        v.get("labelIds").is_none_or(|items| items
            .as_array()
            .is_some_and(|v| v.iter().all(Value::is_string))),
        "Gmail 标签列表格式异常"
    );
    let mut tags = labels(&v);
    if format == "minimal"
        && let Some(id) = exists
    {
        db.transaction(|db| {
            let current: String =
                db.conn
                    .query_row("SELECT labels FROM mail WHERE id=?", [id], |r| r.get(0))?;
            let current: Vec<String> = serde_json::from_str(&current)?;
            db.overlay_pending(uid, &mut tags)?;
            let hidden = tags.iter().any(|s| matches!(s.as_str(), "SPAM" | "TRASH"));
            if current
                .iter()
                .any(|s| matches!(s.as_str(), "MUTED" | "SNOOZED"))
            {
                tags.retain(|s| s != "INBOX");
            }
            let delta = Delta {
                snooze: hidden.then_some(0),
                add: tags
                    .iter()
                    .filter(|t| !current.contains(t))
                    .cloned()
                    .collect(),
                remove: current
                    .iter()
                    .filter(|t| {
                        !tags.contains(t)
                            && !t.starts_with("local:")
                            && t.as_str() != "MUTED"
                            && (hidden || t.as_str() != "SNOOZED")
                    })
                    .cloned()
                    .collect(),
                ..Default::default()
            };
            if !delta.add.is_empty() || !delta.remove.is_empty() {
                db.modify(&[id], &delta, false)?;
            }
            Ok(())
        })?;
        return Ok(false);
    }
    let raw = v["raw"].as_str().context("无法读取 Gmail 邮件内容")?;
    let bytes = URL_SAFE_NO_PAD
        .decode(raw)
        .or_else(|_| URL_SAFE.decode(raw))?;
    // A single unreadable MIME message must not block later history. Preserve
    // its unmodified source. Missing or invalid transport data remains an error.
    ensure!(
        !bytes.is_empty() && bytes.len() <= mime::MAIL_LIMIT,
        "Gmail 原始邮件为空或过大"
    );
    let mut m = match mime::parse(&bytes) {
        Ok(m) => m,
        Err(_) => {
            ensure!(exists.is_none(), "未能解析 Gmail 邮件，已保留现有本地内容");
            Message {
                ts: now(),
                size: bytes.len() as u64,
                subject: "无法解析的 Gmail 邮件".into(),
                text: "这封邮件的 MIME 格式异常，原始内容已保留。可将下方附件另存为 EML 文件。"
                    .into(),
                parts: vec![Part {
                    name: "原始邮件.eml".into(),
                    mime: "message/rfc822".into(),
                    size: bytes.len(),
                    data: bytes,
                    ..Part::default()
                }],
                ..Message::default()
            }
        }
    };
    m.uid = uid.into();
    m.thread = v["threadId"]
        .as_str()
        .context("Gmail 缺少会话编号")?
        .to_owned();
    if let Some(t) = v["internalDate"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok())
    {
        m.ts = t / 1000;
    }
    m.size = v["sizeEstimate"].as_u64().unwrap_or(m.size);
    m.labels = tags;
    db.upsert(&m)?;
    Ok(exists.is_none() && m.has(bits::INBOX) && m.has(bits::UNREAD))
}
#[derive(Default, Debug)]
pub struct SyncStats {
    pub added: usize,
    pub checked: usize,
    pub full: bool,
}
pub fn sync(
    db: &Store,
    api: &mut impl Api,
    mut progress: impl FnMut(usize) -> bool,
) -> Result<SyncStats> {
    let mut stats = SyncStats::default();
    if let Some(start) = db.get("history_id")?
        && !start.is_empty()
    {
        let mut page = None;
        let mut visited = BTreeSet::new();
        let mut updates = BTreeSet::new();
        let mut removed = BTreeSet::new();
        let mut incoming = BTreeSet::new();
        let cursor = loop {
            let path = with_token(
                &format!("history?maxResults=500&startHistoryId={}", segment(&start)),
                &page,
            );
            let resp = api.call("GET", &path, None)?;
            if resp.code == 404 {
                break None;
            }
            let v = resp.require()?;
            ensure!(
                v.is_object() && v.get("history").is_none_or(Value::is_array),
                "Gmail 变更记录格式异常"
            );
            for h in entries(&v, "history") {
                ensure!(
                    h.is_object() && h.get("messages").is_none_or(Value::is_array),
                    "Gmail 变更记录格式异常"
                );
                for k in [
                    "messagesAdded",
                    "messagesDeleted",
                    "labelsAdded",
                    "labelsRemoved",
                ] {
                    ensure!(
                        h.get(k).is_none_or(Value::is_array),
                        "Gmail 变更列表格式异常"
                    );
                    for e in entries(h, k) {
                        let id = e["message"]["id"]
                            .as_str()
                            .filter(|id| !id.is_empty())
                            .context("Gmail 变更缺少邮件编号")?;
                        match k {
                            "messagesDeleted" => {
                                removed.insert(id.to_string());
                                updates.remove(id);
                                incoming.remove(id);
                            }
                            "messagesAdded" => {
                                updates.insert(id.to_string());
                                incoming.insert(id.to_string());
                                removed.remove(id);
                            }
                            _ => {
                                if !removed.contains(id) {
                                    updates.insert(id.to_string());
                                }
                            }
                        }
                    }
                }
                if h.get("messagesAdded").is_none()
                    && h.get("messagesDeleted").is_none()
                    && h.get("labelsAdded").is_none()
                    && h.get("labelsRemoved").is_none()
                {
                    for m in entries(h, "messages") {
                        let id = m["id"]
                            .as_str()
                            .filter(|id| !id.is_empty())
                            .context("Gmail 变更缺少邮件编号")?;
                        if !removed.contains(id) {
                            updates.insert(id.into());
                        }
                    }
                }
            }
            page = next(&v, &mut visited)?;
            ensure!(progress(stats.checked), "同步已暂停");
            if page.is_none() {
                break Some(
                    v["historyId"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .context("增量同步缺少游标")?
                        .to_string(),
                );
            }
        };
        if let Some(cursor) = cursor {
            for uid in updates {
                ensure!(progress(stats.checked), "同步已暂停");
                stats.added += usize::from(fetch(db, api, &uid, !incoming.contains(&uid))?);
                stats.checked += 1;
            }
            db.transaction(|db| {
                for id in removed {
                    db.remove(&id)?;
                }
                db.set("history_id", &cursor)
            })?;
            return Ok(stats);
        }
        db.set("history_id", "")?;
    }
    // Snapshot the history cursor before listing. Deltas that arrive during
    // the snapshot are read on the very next sync. Never prune on a partial run.
    stats.full = true;
    let saved = db.get("snapshot_history")?.filter(|id| !id.is_empty());
    let mut page = db.get("snapshot_page")?.filter(|p| !p.is_empty());
    let seen: i64 = db
        .conn
        .query_row("SELECT count(*) FROM seen", [], |r| r.get(0))?;
    let (cursor, cutoff) = if let Some(id) = saved
        && (seen > 0 || page.is_some())
    {
        stats.checked = seen as usize;
        let cutoff = db
            .get("snapshot_cutoff")?
            .context("快照缺少本地边界")?
            .parse::<i64>()?;
        (id, cutoff)
    } else {
        let profile = api.get("profile")?;
        if let Some(email) = profile["emailAddress"].as_str() {
            let account = db.settings()?.account;
            ensure!(
                email.eq_ignore_ascii_case(&account),
                "Gmail 账号与本地数据库不一致，已停止同步"
            );
        }
        let cursor = profile["historyId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("Gmail 账号缺少同步游标")?
            .to_owned();
        page = None;
        let cutoff = db.transaction(|db| {
            let cutoff: i64 =
                db.conn
                    .query_row("SELECT COALESCE(MAX(id),0) FROM mail", [], |r| r.get(0))?;
            db.conn.execute("DELETE FROM seen", [])?;
            db.set("snapshot_history", &cursor)?;
            db.set("snapshot_page", "")?;
            db.set("snapshot_cutoff", &cutoff.to_string())?;
            Ok(cutoff)
        })?;
        (cursor, cutoff)
    };
    let mut visited: BTreeSet<_> = page.iter().cloned().collect();
    loop {
        let url = with_token("messages?includeSpamTrash=true&maxResults=500", &page);
        let response = api.call("GET", &url, None)?;
        if page.is_some() && matches!(response.code, 400 | 404 | 410) {
            db.set("snapshot_history", "")?;
            bail!("Gmail 列表分页标识已失效，下次将重新核对完整列表");
        }
        let v = response.require()?;
        ensure!(
            v.is_object() && v.get("messages").is_none_or(Value::is_array),
            "Gmail 邮件列表格式异常"
        );
        ensure!(
            entries(&v, "messages").next().is_some()
                || stats.checked > 0
                || v["resultSizeEstimate"].as_u64() == Some(0),
            "未收到有效的完整列表，不会清理本地邮件"
        );
        for m in entries(&v, "messages") {
            let uid = m["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .context("Gmail 返回空编号")?;
            ensure!(progress(stats.checked), "同步已暂停");
            if db
                .conn
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM seen WHERE uid=?)")?
                .query_row([uid], |r| r.get::<_, bool>(0))?
            {
                continue;
            }
            fetch(db, api, uid, true)?;
            db.conn
                .execute("INSERT OR IGNORE INTO seen VALUES(?)", [uid])?;
            stats.checked += 1;
        }
        let next = next(&v, &mut visited)?;
        if next.is_none() {
            break;
        }
        page = next;
        db.set("snapshot_page", page.as_deref().unwrap_or_default())?;
    }
    db.transaction(|db|{
        // Protect messages composed or imported while the mailbox was syncing.
        let gone=db.conn.prepare("SELECT uid FROM mail WHERE id<=? AND uid NOT LIKE 'local:%' AND uid NOT IN(SELECT uid FROM seen)")?
            .query_map([cutoff],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        for uid in gone{db.remove(&uid)?;}
        db.conn.execute("DELETE FROM seen",[])?;
        db.conn.execute("DELETE FROM kv WHERE key IN ('snapshot_history','snapshot_cutoff','snapshot_page')",[])?;
        db.set("history_id",&cursor)
    })?;
    Ok(stats)
}
fn remote_tags(tags: &[String]) -> Vec<&str> {
    tags.iter()
        .map(String::as_str)
        .filter(|s| !matches!(*s, "MUTED" | "SNOOZED") && !s.starts_with("local:"))
        .collect()
}
pub fn modify(api: &mut impl Api, uid: &str, d: &Delta) -> Result<()> {
    let (mut add, mut remove) = (remote_tags(&d.add), remote_tags(&d.remove));
    if add.contains(&"TRASH") || remove.contains(&"TRASH") {
        let path = if add.contains(&"TRASH") {
            "trash"
        } else {
            "untrash"
        };
        let resp = api.call("POST", &format!("messages/{}/{path}", segment(uid)), None)?;
        if resp.code == 404 {
            return Ok(());
        }
        resp.require()?;
        add.retain(|s| *s != "TRASH");
        remove.retain(|s| *s != "TRASH");
    }
    if add.is_empty() && remove.is_empty() {
        return Ok(());
    }
    let result = api.call(
        "POST",
        &format!("messages/{}/modify", segment(uid)),
        Some(&json!({"addLabelIds":add,"removeLabelIds":remove})),
    )?;
    if result.code != 404 {
        result.require()?;
    }
    Ok(())
}
pub fn save_label(api: &mut impl Api, id: Option<&str>, name: &str, color: &str) -> Result<String> {
    let mut body = json!({"name":name});
    if !color.is_empty() {
        ensure!(LABEL_COLORS.contains(&color), "不支持的标签颜色");
        body["color"] = json!({"textColor":"#ffffff", "backgroundColor":color});
    }
    if let Some(id) = id {
        ensure!(
            !id.starts_with("local:") && bits::label(&id.to_lowercase()) == bits::USER,
            "仅可修改自定义 Gmail 标签"
        );
        api.call("PATCH", &format!("labels/{}", segment(id)), Some(&body))?
            .require()?;
        return Ok(id.to_string());
    }
    body["labelListVisibility"] = json!("labelShow");
    body["messageListVisibility"] = json!("show");
    let r = api.call("POST", "labels", Some(&body))?.require()?;
    Ok(r["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .context("Google 未返回标签编号")?
        .to_owned())
}
pub fn delete_label(api: &mut impl Api, id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && !id.starts_with("local:")
            && bits::label(&id.to_lowercase()) == bits::USER,
        "仅可移除自定义 Gmail 标签"
    );
    let reply = api.call("DELETE", &format!("labels/{}", segment(id)), None)?;
    if reply.code != 404 {
        reply.require()?;
    }
    Ok(())
}
pub fn vacation(api: &mut impl Api, reply: &Vacation) -> Result<()> {
    api.call(
        "PUT",
        "settings/vacation",
        Some(&serde_json::to_value(reply)?),
    )?
    .require()?;
    Ok(())
}
pub fn create_rule(api: &mut impl Api, rule: &Rule) -> Result<String> {
    let add = remote_tags(&rule.changes.add);
    let remove = remote_tags(&rule.changes.remove);
    ensure!(
        add.len() == rule.changes.add.len() && remove.len() == rule.changes.remove.len(),
        "Gmail 过滤器不能使用本机专属标签"
    );
    ensure!(
        add.iter()
            .filter(|s| bits::label(&s.to_lowercase()) == bits::USER)
            .count()
            <= 1,
        "一条 Gmail 过滤器只能添加一个自定义标签"
    );
    ensure!(
        !rule.query.trim().is_empty()
            && (!add.is_empty() || !remove.is_empty())
            && !add.iter().any(|s| remove.contains(s)),
        "请检查过滤条件和操作"
    );
    let payload = json!({"criteria":{"query":rule.query},"action":{"addLabelIds":add,"removeLabelIds":remove}});
    let v = api
        .call("POST", "settings/filters", Some(&payload))?
        .require()?;
    Ok(v["id"].as_str().context("未返回过滤器编号")?.into())
}
pub fn delete_rule(api: &mut impl Api, id: &str) -> Result<()> {
    let reply = api.call("DELETE", &format!("settings/filters/{}", segment(id)), None)?;
    if reply.code != 404 {
        reply.require()?;
    }
    Ok(())
}
fn raw_message(thread: &str, raw: &str) -> Value {
    let mut body = json!({"raw":raw});
    if !thread.is_empty() {
        body["threadId"] = json!(thread);
    }
    body
}
pub fn send(api: &mut impl Api, thread: &str, raw: &str) -> Result<Reply> {
    api.call("POST", "messages/send", Some(&raw_message(thread, raw)))
}
pub fn send_draft(api: &mut impl Api, id: &str, thread: &str, raw: &str) -> Result<Reply> {
    api.call(
        "POST",
        "drafts/send",
        Some(&json!({"id":id,"message":raw_message(thread,raw)})),
    )
}
// Gmail draft IDs are stable, but each replacement has a fresh message ID.
// An offline editor may know only that version. Never guess from a subject.
pub fn current_draft(api: &mut impl Api, d: &Draft) -> Result<Option<String>> {
    if d.gmail_id.is_empty() && d.gmail_version.is_empty() {
        return Ok(None);
    }
    ensure!(!d.gmail_version.is_empty(), "草稿版本未知，请另存一份");
    let id = if d.gmail_id.is_empty() {
        let mut token = None;
        let mut visited = BTreeSet::new();
        loop {
            let data = api.get(&with_token("drafts?maxResults=500", &token))?;
            if let Some(found) = entries(&data, "drafts")
                .find(|v| v["message"]["id"].as_str() == Some(&d.gmail_version))
            {
                break found["id"]
                    .as_str()
                    .context("Gmail 草稿编号缺失")?
                    .to_owned();
            }
            token = next(&data, &mut visited)?;
            ensure!(
                token.is_some(),
                "Gmail 草稿已被修改或删除。本机副本已保留，请检查后另存"
            );
        }
    } else {
        d.gmail_id.clone()
    };
    let reply = api.call(
        "GET",
        &format!("drafts/{}?format=minimal", segment(&id)),
        None,
    )?;
    ensure!(reply.code != 404, "Gmail 草稿已被移除。本机副本已保留");
    let data = reply.require()?;
    ensure!(
        data["id"].as_str() == Some(&id)
            && data["message"]["id"].as_str() == Some(&d.gmail_version),
        "其他设备已修改 Gmail 草稿。本机副本已保留，请检查后另存"
    );
    Ok(Some(id))
}
pub fn save_remote_draft(api: &mut impl Api, d: &Draft, account: &str) -> Result<(String, String)> {
    ensure!(!d.is_empty(), "请先填写草稿");
    let mid = format!("{}@mailgull.local", unique());
    let raw = URL_SAFE_NO_PAD.encode(mime::draft_rfc822(d, account, &mid)?);
    let payload = json!({"message":raw_message(&d.thread,&raw)});
    let result = if let Some(id) = current_draft(api, d)? {
        api.call("PUT", &format!("drafts/{}", segment(&id)), Some(&payload))?
    } else {
        api.call("POST", "drafts", Some(&payload))?
    }
    .require()?;
    let id = result["id"].as_str().context("Gmail 未返回草稿编号")?;
    let version = result["message"]["id"]
        .as_str()
        .context("Gmail 未返回草稿版本")?;
    Ok((id.to_owned(), version.to_owned()))
}
pub fn was_sent(api: &mut impl Api, mid: &str) -> Result<bool> {
    let r = api.get(&format!(
        "messages?maxResults=1&q={}",
        segment(&format!("in:sent rfc822msgid:{mid}"))
    ))?;
    ensure!(
        r.is_object() && r.get("messages").is_none_or(Value::is_array),
        "核实结果格式异常，投递状态不变"
    );
    if let Some(m) = entries(&r, "messages").next() {
        ensure!(
            m["id"].as_str().is_some_and(|id| !id.is_empty()),
            "核实结果缺少邮件编号，投递状态不变"
        );
        return Ok(true);
    }
    ensure!(
        r["resultSizeEstimate"].as_u64() == Some(0) && r.get("nextPageToken").is_none(),
        "核实结果不完整，投递状态不变"
    );
    Ok(false)
}
