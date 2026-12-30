use super::Store;
use crate::model::{Delta, bits::*, email};
use anyhow::Result;
use rusqlite::params;
use std::collections::BTreeMap;

const INBOX_MASK: u64 = INBOX | HIDDEN | DRAFT | SENT | PERSONAL | CATEGORIES;

pub(super) fn eligible(uid: &str, tags: &[String]) -> bool {
    (uid.starts_with("imap:") || uid.starts_with("pop:")) && labels(tags) & INBOX_MASK == INBOX
}

pub(super) fn infer(
    sender: &str,
    subject: &str,
    headers: &BTreeMap<String, String>,
) -> Option<&'static str> {
    // Discussion lists commonly include unsubscribe links and reply headers too.
    let has = |name: &str| headers.contains_key(name);
    let header = |name: &str| headers.get(name).map_or("", |v| v.trim());
    let post = header("list-post");
    let bulk = has("list-unsubscribe") || header("precedence").eq_ignore_ascii_case("bulk");
    if !post.eq_ignore_ascii_case("no")
        && (!post.is_empty()
            || has("x-mailing-list")
            || header("precedence").eq_ignore_ascii_case("list")
            || (has("list-id") && !bulk))
    {
        return Some("CATEGORY_FORUMS");
    }
    let subject = subject.trim_start().to_ascii_lowercase();
    if has("in-reply-to")
        || has("references")
        || ["re:", "fw:", "fwd:", "回复:", "回复：", "转发:", "转发："]
            .iter()
            .any(|prefix| subject.starts_with(prefix))
    {
        return None;
    }

    let address = email(sender).to_ascii_lowercase();
    let (user, domain) = address.rsplit_once('@')?;
    let mentions = |terms: &[&str]| terms.iter().any(|term| subject.contains(term));
    // Account and transaction notifications can come from social sites or bulk senders.
    if mentions(&[
        "验证码",
        "安全提醒",
        "登录提醒",
        "密码重置",
        "支付成功",
        "订单确认",
        "已发货",
        "电子发票",
        "电子账单",
        "账单通知",
        "verification code",
        "security alert",
        "password reset",
        "order confirmation",
        "payment received",
        "your receipt",
    ]) {
        return Some("CATEGORY_UPDATES");
    }
    if [
        "linkedin.com",
        "facebookmail.com",
        "facebook.com",
        "instagram.com",
        "twitter.com",
        "x.com",
        "pinterest.com",
        "redditmail.com",
        "weibo.com",
        "zhihu.com",
        "douban.com",
        "bilibili.com",
        "xiaohongshu.com",
    ]
    .iter()
    .any(|site| {
        domain
            .strip_suffix(site)
            .is_some_and(|s| s.is_empty() || s.ends_with('.'))
    }) || mentions(&[
        "关注了你",
        "赞了你",
        "好友申请",
        "给你发来私信",
        "started following you",
        "liked your",
        "friend request",
    ]) {
        return Some("CATEGORY_SOCIAL");
    }
    if matches!(user, "newsletter" | "marketing" | "offers" | "promotions")
        || mentions(&[
            "限时优惠",
            "优惠券",
            "促销",
            "特惠",
            "折扣",
            "新品上市",
            "% off",
            "special offer",
            "newsletter",
        ])
    {
        return Some("CATEGORY_PROMOTIONS");
    }
    if header("auto-submitted").eq_ignore_ascii_case("auto-generated")
        || matches!(
            user,
            "notify"
                | "notification"
                | "notifications"
                | "alerts"
                | "updates"
                | "security"
                | "billing"
        )
    {
        return Some("CATEGORY_UPDATES");
    }
    if bulk {
        return Some("CATEGORY_PROMOTIONS");
    }
    if matches!(user, "noreply" | "no-reply" | "donotreply" | "do-not-reply") {
        return Some("CATEGORY_UPDATES");
    }
    None
}

impl Store {
    // Only read envelope fields and relevant headers, never cached bodies or attachments.
    pub(super) fn cached_category(&self, id: i64) -> Result<Option<&'static str>> {
        let headers = self
            .conn
            .prepare_cached(
                "SELECT name,value FROM headers WHERE mail=? AND name IN
             ('list-post','x-mailing-list','list-id','precedence','in-reply-to','references',
              'auto-submitted','list-unsubscribe')",
            )?
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(self
            .conn
            .prepare_cached("SELECT sender,subject FROM mail WHERE id=?")?
            .query_row([id], |r| {
                Ok(infer(
                    r.get_ref(0)?.as_str()?,
                    r.get_ref(1)?.as_str()?,
                    &headers,
                ))
            })?)
    }

    pub(super) fn backfill_inbox_categories(&self) -> Result<()> {
        if self.get("inbox_categories")?.is_some() {
            return Ok(());
        }
        self.transaction(|db| {
            let ids = db.ids(
                "SELECT id FROM mail WHERE (uid GLOB 'imap:*' OR uid GLOB 'pop:*')
                 AND (flags & ?1)=?2",
                params![INBOX_MASK, INBOX],
            )?;
            for id in ids {
                if let Some(tag) = db.cached_category(id)? {
                    db.modify(&[id], &Delta::new(&[tag], &[]), false)?;
                }
            }
            db.set("inbox_categories", "1")
        })
    }
}
