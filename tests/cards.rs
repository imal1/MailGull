use anyhow::Result;
use mailgull::{
    cards, mime,
    model::{Message, bits, now},
    store::Store,
};

fn invoice(id: u64, body: &str) -> Message {
    let cards = cards::extract("", "本期账单", body);
    assert_eq!(cards.len(), 1);
    Message {
        uid: id.to_string(),
        thread: id.to_string(),
        ts: 100 + id as i64,
        cards,
        ..Message::default()
    }
}
#[test]
fn linked_bills_revise_or_cancel_local_reminder() -> Result<()> {
    let db = Store::memory()?;
    let first = invoice(
        1,
        "账单号：B-17\n应付金额：438\n币种：CNY\n到期日：2099-02-01\n付款状态：unpaid",
    );
    let due = first.cards[0].due.unwrap();
    let key = &first.cards[0].key;
    db.upsert(&first)?;
    assert!(db.toggle_reminder(key, due)?);
    assert!(db.reminder_changes(now())?.is_empty());
    let second = invoice(2, "账单号：B-17\n到期日：2099年02月12日 14:20");
    let new_due = second.cards[0].due.unwrap();
    let second_id = db.upsert(&second)?;
    assert_eq!(
        db.reminder_changes(now())?,
        vec![(key.clone(), Some(new_due))]
    );
    let (id, latest) = db.latest_card(key)?.unwrap();
    assert_eq!(id, second_id);
    assert_eq!(latest.due, Some(new_due));
    assert!(latest.lines.iter().any(|(_, v)| v == "CNY 438"));
    assert!(!db.toggle_reminder(key, new_due)?);
    assert!(db.toggle_reminder(key, due).is_err());
    assert!(db.toggle_reminder(key, new_due)?);
    db.upsert(&invoice(
        3,
        "账单号：B-17\n付款状态：https://schema.org/PaymentComplete",
    ))?;
    assert_eq!(db.reminder_changes(now())?, vec![(key.clone(), None)]);
    let paid = db.latest_card(key)?.unwrap().1;
    assert!(paid.settled);
    assert_eq!(paid.due, None);
    assert!(db.reminder_changes(now())?.is_empty());
    Ok(())
}
#[test]
fn canceled_event_hides_spam_respects_time_zone() -> Result<()> {
    let db = Store::memory()?;
    let parse = |host: &str, status: &str| {
        mime::parse(format!("From: tickets@{host}\r\nSubject: event\r\nContent-Type: text/calendar; charset=utf-8\r\n\r\nBEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:party\r\nDTSTART;TZID=America/Los_Angeles:20990621T190000\r\nLOCATION:Room\\, \r\n 501\r\nSUMMARY:Meeting\r\nSTATUS:{status}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n").as_bytes())
    };
    let event = parse("example.test", "CONFIRMED")?;
    assert_eq!(event.cards.len(), 1);
    let ts = event.cards[0].due.unwrap();
    assert_eq!(
        ts,
        chrono::DateTime::parse_from_rfc3339("2099-06-22T02:00:00Z")?.timestamp()
    );
    assert!(event.cards[0].lines.iter().any(|(_, v)| v == "Room, 501"));
    db.upsert(&event)?;
    let key = &event.cards[0].key;
    db.toggle_reminder(key, ts)?;
    db.upsert(&parse("other.test", "CANCELLED")?)?;
    let mut cancel = parse("example.test", "CANCELLED")?;
    cancel.labels = vec!["SPAM".into()];
    db.upsert(&cancel)?;
    assert!(db.reminder_changes(now())?.is_empty());
    assert_ne!(cancel.flags() & bits::HIDDEN, 0);
    cancel.labels = vec!["INBOX".into()];
    db.upsert(&cancel)?;
    assert_eq!(db.reminder_changes(now())?, vec![(key.clone(), None)]);
    assert!(db.latest_card(key)?.unwrap().1.canceled);
    Ok(())
}
#[test]
fn order_and_parcel_keep_distinct_keys_and_later_status() {
    let found = cards::extract(
        "",
        "订单确认",
        "订单号: F33\n商品: 茶杯\n运单号: M141\n物流状态: 已揽收",
    );
    let order = found.iter().find(|c| c.kind == "订单").unwrap();
    let parcel = found.iter().find(|c| c.kind == "包裹").unwrap();
    assert_eq!(order.key, "订单:F33");
    assert!(parcel.lines.iter().any(|(_, v)| v == "F33"));
    let mut later = cards::extract("", "派件", "运单号: M141\n配送进度: 运输中")
        .pop()
        .unwrap();
    later.fill_missing(parcel);
    assert!(later.lines.iter().any(|(_, v)| v == "F33"));
    assert!(later.lines.iter().any(|(_, v)| v == "运输中"));
    assert!(!later.lines.iter().any(|(_, v)| v == "已揽收"));
}

#[test]
fn confirmed_ai_card_preserves_original_parts_and_is_not_duplicated() -> Result<()> {
    use mailgull::model::Part;
    let db = Store::memory()?;
    let msg = Message {
        uid: "a".into(),
        thread: "b".into(),
        from: "bill@example.test".into(),
        parts: vec![Part {
            data: vec![255, 0, 42],
            ..Part::default()
        }],
        ..Message::default()
    };
    let id = db.upsert(&msg)?;
    let card = cards::from_json(
        &serde_json::json!({"@type":"Order","orderNumber":"94"}),
        "sample",
    )
    .remove(0);
    db.accept_card(id, card.clone())?;
    assert!(db.accept_card(id, card).is_err());
    let annotated = db.message(id)?;
    assert_eq!(annotated.cards.len(), 1);
    assert!(annotated.has(bits::PURCHASES));
    assert_eq!(db.attachment(id, 0)?, [255, 0, 42]);
    Ok(())
}
