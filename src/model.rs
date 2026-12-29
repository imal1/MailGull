use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn unique() -> String {
    let mut bytes = [0u8; 16];
    // arc4random_buf is provided by libSystem on Darwin.
    unsafe {
        libc::arc4random_buf(bytes.as_mut_ptr().cast(), bytes.len());
    }
    bytes.iter().map(|v| format!("{v:02x}")).collect()
}

pub fn compact(text: &str, max: usize) -> String {
    let mut result = String::new();
    let mut space = false;
    let mut n = 0;
    for ch in text.chars() {
        if ch.is_whitespace() {
            space = true;
            continue;
        }
        if n >= max {
            result.push('…');
            break;
        }
        if space && n > 0 {
            result.push(' ');
        }
        result.push(ch);
        space = false;
        n += 1;
    }
    result
}

pub fn display_name(s: &str) -> &str {
    let name = s
        .split_once('<')
        .map_or(s, |(n, _)| n)
        .trim()
        .trim_matches('"');
    if name.is_empty() { email(s) } else { name }
}
pub fn email(s: &str) -> &str {
    s.rsplit_once('<')
        .map_or(s, |(_, a)| a.trim_end_matches('>'))
        .trim()
}

pub mod bits {
    pub const INBOX: u64 = 1;
    pub const UNREAD: u64 = 1 << 1;
    pub const STAR: u64 = 1 << 2;
    pub const IMPORTANT: u64 = 1 << 3;
    pub const SPAM: u64 = 1 << 4;
    pub const TRASH: u64 = 1 << 5;
    pub const SENT: u64 = 1 << 6;
    pub const DRAFT: u64 = 1 << 7;
    pub const MUTED: u64 = 1 << 8;
    pub const SNOOZED: u64 = 1 << 9;
    pub const FILE: u64 = 1 << 10;
    pub const IMAGE: u64 = 1 << 11;
    pub const DRIVE: u64 = 1 << 12;
    pub const DOC: u64 = 1 << 13;
    pub const SHEET: u64 = 1 << 14;
    pub const SLIDE: u64 = 1 << 15;
    pub const YOUTUBE: u64 = 1 << 16;
    pub const USER: u64 = 1 << 17;
    pub const SOCIAL: u64 = 1 << 18;
    pub const PROMO: u64 = 1 << 19;
    pub const UPDATES: u64 = 1 << 20;
    pub const FORUMS: u64 = 1 << 21;
    pub const PURCHASES: u64 = 1 << 22;
    pub const RESERVATIONS: u64 = 1 << 23;
    pub const PERSONAL: u64 = 1 << 24;
    pub const CALENDAR: u64 = 1 << 25;
    pub const ENCRYPTED: u64 = 1 << 26;
    pub const SUBSCRIPTION: u64 = 1 << 27;
    pub const CATEGORIES: u64 = SOCIAL | PROMO | UPDATES | FORUMS;
    pub const HIDDEN: u64 = SPAM | TRASH;
    pub const METADATA: u64 = FILE
        | IMAGE
        | DRIVE
        | DOC
        | SHEET
        | SLIDE
        | YOUTUBE
        | PURCHASES
        | RESERVATIONS
        | ENCRYPTED
        | CALENDAR
        | SUBSCRIPTION;
    pub fn label(s: &str) -> u64 {
        match s {
            "inbox" => INBOX,
            "unread" => UNREAD,
            "starred" => STAR,
            "important" => IMPORTANT,
            "spam" => SPAM,
            "trash" => TRASH,
            "sent" => SENT,
            "draft" | "drafts" => DRAFT,
            "muted" => MUTED,
            "snoozed" => SNOOZED,
            "category_social" => SOCIAL,
            "category_promotions" => PROMO,
            "category_updates" => UPDATES,
            "category_forums" => FORUMS,
            "category_personal" => PERSONAL,
            "category_purchases" => PURCHASES,
            "category_reservations" => RESERVATIONS,
            "encryptedmail" => ENCRYPTED,
            "chat" | "scheduled" | "all" | "all_mail" => 0,
            _ => USER,
        }
    }
    pub fn labels(labels: &[String]) -> u64 {
        labels
            .iter()
            .fold(0, |acc, label_text| acc | label(&label_text.to_lowercase()))
    }
}
pub const STARS: [&str; 12] = [
    "yellow-star",
    "orange-star",
    "red-star",
    "purple-star",
    "blue-star",
    "green-star",
    "red-bang",
    "orange-guillemet",
    "yellow-bang",
    "green-check",
    "blue-info",
    "purple-question",
];
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Part {
    pub name: String,
    pub mime: String,
    pub cid: String,
    pub size: usize,
    #[serde(skip)]
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Message {
    pub id: i64,
    pub uid: String,
    pub thread: String,
    pub ts: i64,
    pub size: u64,
    pub from: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub text: String,
    pub attachment_text: String,
    pub html: String,
    pub amp: String,
    pub headers: BTreeMap<String, String>,
    pub rfc_id: String,
    pub references: Vec<String>,
    pub parts: Vec<Part>,
    pub labels: Vec<String>,
    pub snooze: i64,
    pub star: u8,
    pub cards: Vec<crate::cards::Card>,
}

impl Message {
    pub fn flags(&self) -> u64 {
        use bits::*;
        self.metadata_flags() | labels(&self.labels) | if self.snooze > 0 { SNOOZED } else { 0 }
    }
    pub fn metadata_flags(&self) -> u64 {
        use bits::*;
        let mut value = 0;
        for p in &self.parts {
            if p.cid.is_empty() || !p.mime.starts_with("image/") {
                value |= FILE;
            }
            if p.mime.starts_with("image/") {
                value |= IMAGE;
            }
            if p.mime == "text/calendar" {
                value |= CALENDAR;
            }
        }
        for text in [&self.text, &self.html] {
            for (fragment, flag) in [
                ("drive.google.com/", DRIVE),
                ("docs.google.com/document/", DRIVE | DOC),
                ("docs.google.com/spreadsheets/", DRIVE | SHEET),
                ("docs.google.com/presentation/", DRIVE | SLIDE),
                ("youtube.com/", YOUTUBE),
                ("youtu.be/", YOUTUBE),
                ("<img", IMAGE),
            ] {
                if text.contains(fragment) {
                    value |= flag;
                }
            }
        }
        for card in &self.cards {
            match card.kind.as_str() {
                "订单" | "包裹" => value |= PURCHASES,
                "航班" | "住宿" | "行程" | "活动" => value |= RESERVATIONS,
                _ => {}
            }
        }
        if self.headers.contains_key("list-unsubscribe") {
            value |= SUBSCRIPTION;
        }
        if self.headers.contains_key("x-google-calendar-notification") {
            value |= CALENDAR;
        }
        if self.headers.get("content-type").is_some_and(|t| {
            let t = t.to_ascii_lowercase();
            (t.contains("pkcs7-mime") && !t.contains("signed-data"))
                || t.contains("multipart/encrypted")
        }) {
            value |= ENCRYPTED;
        }
        value
    }
    pub fn has(&self, flag: u64) -> bool {
        self.flags() & flag != 0
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub id: String,
    pub thread: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub body: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub files: Vec<PathBuf>,
    pub rich: bool,
    pub styles: crate::rich::Styles,
    pub updated: i64,
    pub gmail_id: String,
    /// The immutable version (Gmail message ID) from which we started editing.
    pub gmail_version: String,
}

impl Draft {
    pub fn blank() -> Self {
        Self {
            id: unique(),
            updated: now(),
            rich: true,
            ..Self::default()
        }
    }
    pub fn is_empty(&self) -> bool {
        [&self.to, &self.cc, &self.bcc, &self.subject, &self.body]
            .iter()
            .all(|s| s.is_empty())
            && self.files.is_empty()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Delta {
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub star: Option<u8>,
    pub snooze: Option<i64>,
}
impl Delta {
    pub fn new(add: &[&str], remove: &[&str]) -> Self {
        Self {
            add: add.iter().map(|t| t.to_string()).collect(),
            remove: remove.iter().map(|t| t.to_string()).collect(),
            ..Self::default()
        }
    }
    pub fn apply(&self, labels: &mut Vec<String>) {
        labels.retain(|v| !self.remove.contains(v));
        for s in &self.add {
            if !labels.contains(s) {
                labels.push(s.clone());
            }
        }
    }
    pub fn has_remote(&self) -> bool {
        self.add
            .iter()
            .chain(&self.remove)
            .any(|s| !matches!(s.as_str(), "MUTED" | "SNOOZED") && !s.starts_with("local:"))
    }
}

pub const LABEL_COLORS: [&str; 8] = [
    "#434343", "#285bac", "#0b804b", "#653e9b", "#b65775", "#ac2b16", "#a46a21", "#0d3b44",
];

#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub id: i64,
    pub star_id: i64,
    pub tid: i64,
    pub ts: i64,
    pub flags: u64,
    pub count: usize,
    pub subject: String,
    pub sender: String,
    pub snippet: String,
    pub labels: Vec<String>,
    pub star: u8,
    pub files: String,
}
impl Summary {
    pub fn has(&self, flag: u64) -> bool {
        self.flags & flag != 0
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub account: String,
    pub aliases: Vec<String>,
    pub signature: String,
    pub dark: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glass: Option<u8>,
    pub compact: bool,
    pub split: bool,
    pub notifications: bool,
    pub undo: u32,
    pub model_url: String,
    pub model: String,
    pub model_local_confirmed: bool,
    pub disable_stream: bool,
    pub disable_auto_update: bool,
    pub model_key_saved: bool,
    pub translation: String,
    pub vacation: Vacation,
    pub filters: Vec<Rule>,
    pub block_remote_images: bool,
    pub trusted_senders: Vec<String>,
    pub oauth_client_id: String,
    pub mail: Option<crate::mail::Config>,
}
impl Settings {
    pub fn with_account(address: &str) -> Self {
        Self {
            account: address.into(),
            undo: 10,
            translation: "简体中文".into(),
            model_url: "http://127.0.0.1:3425/v1".into(),
            ..Self::default()
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Rule {
    pub id: String,
    pub query: String,
    pub changes: Delta,
    pub forward: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Vacation {
    pub enable_auto_reply: bool,
    pub response_subject: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub response_body_plain_text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub response_body_html: String,
    pub restrict_to_contacts: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restrict_to_domain: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_time: Option<String>,
}
impl Vacation {
    pub fn body(&self) -> String {
        if self.response_body_html.is_empty() {
            return self.response_body_plain_text.clone();
        }
        let mut text = String::new();
        let mut skip = 0usize;
        for node in crate::markup::parse(&self.response_body_html) {
            if matches!(node.tag.as_str(), "head" | "script" | "style" | "template") {
                if node.end {
                    skip = skip.saturating_sub(1);
                } else {
                    skip += 1;
                }
            }
            if skip > 0 {
                continue;
            }
            if node.tag.is_empty() {
                text.push_str(&node.text);
            } else if node.end && matches!(node.tag.as_str(), "br" | "div" | "p" | "li") {
                text.push('\n');
            }
        }
        text.trim_end().into()
    }
    pub fn show_time(value: &Option<String>) -> String {
        value
            .as_ref()
            .and_then(|s| s.parse().ok())
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|dt| {
                dt.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default()
    }
    pub fn edit_time(text: &str, old: &Option<String>) -> anyhow::Result<Option<String>> {
        use chrono::TimeZone;
        if text.trim() == Self::show_time(old) {
            return Ok(old.clone());
        }
        if text.trim().is_empty() {
            return Ok(None);
        }
        let dt = chrono::NaiveDateTime::parse_from_str(text.trim(), "%Y-%m-%d %H:%M")
            .map_err(|_| anyhow::anyhow!("时间格式应为 YYYY-MM-DD HH:MM"))?;
        let local = chrono::Local
            .from_local_datetime(&dt)
            .single()
            .ok_or_else(|| anyhow::anyhow!("请检查本地时间"))?;
        Ok(Some(local.timestamp_millis().to_string()))
    }
}
