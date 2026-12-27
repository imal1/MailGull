use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Card {
    pub kind: String,
    pub key: String,
    pub title: String,
    pub lines: Vec<(String, String)>,
    pub due: Option<i64>,
    pub canceled: bool,
    #[serde(default)]
    pub settled: bool,
}

use crate::{
    markup::{self, Node},
    model::compact,
};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

fn parse_time(text: &str) -> Option<i64> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(text) {
        return Some(dt.timestamp());
    }
    let normalized = text
        .trim()
        .replace(['/', '年', '月'], "-")
        .replace('日', "")
        .replace('T', " ");
    for f in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(&normalized, f) {
            return Local
                .from_local_datetime(&dt)
                .earliest()
                .map(|dt| dt.timestamp());
        }
    }
    let day = NaiveDate::parse_from_str(&normalized, "%Y-%m-%d").ok()?;
    Local
        .from_local_datetime(&day.and_hms_opt(9, 0, 0)?)
        .earliest()
        .map(|dt| dt.timestamp())
}
fn scalar(value: &Value) -> String {
    match value {
        Value::Number(n) => n.to_string(),
        Value::String(s) => compact(s, 160),
        Value::Object(_) => [
            "name",
            "value",
            "text",
            "iataCode",
            "addressLocality",
            "@id",
        ]
        .iter()
        .find_map(|k| value.get(k).map(scalar))
        .unwrap_or_default(),
        Value::Array(a) => a
            .iter()
            .map(scalar)
            .take(5)
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join("，"),
        _ => String::new(),
    }
}
fn path<'a>(mut v: &'a Value, path: &str) -> Option<&'a Value> {
    for key in path.split('.') {
        if let Value::Array(a) = v {
            v = a.first()?;
        }
        v = v.get(key)?;
    }
    Some(v)
}
fn pick(v: &Value, paths: &str) -> String {
    paths
        .split('|')
        .filter_map(|key| path(v, key).map(scalar))
        .find(|text| !text.is_empty())
        .unwrap_or_default()
}
fn kind(t: &str) -> Option<&'static str> {
    Some(match t.rsplit(['/', ':']).next()? {
        "Order" => "订单",
        "ParcelDelivery" => "包裹",
        "FlightReservation" | "Flight" => "航班",
        "LodgingReservation" | "HotelReservation" => "住宿",
        "TrainReservation"
        | "BusReservation"
        | "RentalCarReservation"
        | "TaxiReservation"
        | "Trip"
        | "Reservation" => "行程",
        "Invoice" | "Bill" => "账单",
        "EventReservation" | "Event" | "Ticket" => "活动",
        _ => return None,
    })
}
fn parse_item(v: &Value, subject: &str) -> Option<Card> {
    let typ = v.get("@type")?;
    let k = if let Some(types) = typ.as_array() {
        types.iter().find_map(|t| kind(&scalar(t)))
    } else {
        kind(&scalar(typ))
    }?;
    let (key_fields, name_fields, fields): (&str, &str, &[(&str, &str)]) = match k {
        "订单" => (
            "orderNumber|identifier|confirmationNumber",
            "merchant.name|seller.name|name",
            &[
                ("订单号", "orderNumber|identifier"),
                (
                    "商品",
                    "acceptedOffer.itemOffered.name|orderedItem.name|description",
                ),
                ("金额", "price|totalPaymentDue|acceptedOffer.price"),
                ("状态", "orderStatus"),
                ("日期", "orderDate"),
            ],
        ),
        "包裹" => (
            "trackingNumber|partOfOrder.orderNumber",
            "carrier.name|provider.name|name",
            &[
                ("运单号", "trackingNumber"),
                ("承运方", "carrier.name|provider.name"),
                ("订单号", "partOfOrder.orderNumber"),
                (
                    "进度",
                    "deliveryStatus.name|deliveryStatus.description|deliveryStatus|orderStatus",
                ),
                ("预计送达", "expectedArrivalUntil|expectedArrivalFrom"),
            ],
        ),
        "航班" => (
            "reservationNumber|reservationId|reservationFor.flightNumber|flightNumber",
            "reservationFor.airline.name|reservationFor.provider.name|airline.name|name",
            &[
                ("航班", "reservationFor.flightNumber|flightNumber"),
                ("出发", "reservationFor.departureAirport|departureAirport"),
                ("抵达", "reservationFor.arrivalAirport|arrivalAirport"),
                ("起飞", "reservationFor.departureTime|departureTime"),
                ("到达", "reservationFor.arrivalTime|arrivalTime"),
                (
                    "航站楼",
                    "reservationFor.departureTerminal|departureTerminal",
                ),
                (
                    "座位",
                    "reservedTicket.ticketedSeat.seatNumber|airplaneSeat",
                ),
                ("预订号", "reservationNumber|reservationId"),
            ],
        ),
        "住宿" => (
            "reservationNumber|reservationId",
            "reservationFor.name|lodgingBusiness.name|name",
            &[
                ("入住", "checkinTime|checkInTime"),
                ("离店", "checkoutTime|checkOutTime"),
                (
                    "地址",
                    "reservationFor.address.streetAddress|reservationFor.address|address",
                ),
                ("房型", "lodgingUnitType"),
                ("预订号", "reservationNumber|reservationId"),
            ],
        ),
        "账单" => (
            "confirmationNumber|invoiceNumber|identifier|accountId",
            "provider.name|broker.name|name",
            &[
                ("账单号", "confirmationNumber|invoiceNumber|accountId"),
                ("应付", "totalPaymentDue.value|totalPaymentDue|price"),
                ("最低还款", "minimumPaymentDue"),
                ("截止", "paymentDueDate|paymentDue"),
                ("付款状态", "paymentStatus"),
            ],
        ),
        "活动" => (
            "reservationNumber|reservationId|ticketNumber|identifier|reservedTicket.ticketNumber",
            "reservationFor.name|ticketedEvent.name|name",
            &[
                (
                    "时间",
                    "reservationFor.startDate|ticketedEvent.startDate|startDate",
                ),
                (
                    "场地",
                    "reservationFor.location.name|ticketedEvent.location.name|location.name|location",
                ),
                (
                    "座位",
                    "reservedTicket.ticketedSeat.seatNumber|ticketedSeat.seatNumber|seatNumber",
                ),
                (
                    "票号",
                    "reservedTicket.ticketNumber|ticketNumber|reservationNumber|reservationId",
                ),
            ],
        ),
        _ => (
            "reservationNumber|reservationId|identifier",
            "reservationFor.name|name",
            &[
                (
                    "车次",
                    "reservationFor.trainNumber|reservationFor.busNumber",
                ),
                (
                    "出发",
                    "reservationFor.departureStation|reservationFor.departureBusStop",
                ),
                (
                    "抵达",
                    "reservationFor.arrivalStation|reservationFor.arrivalBusStop",
                ),
                ("时间", "reservationFor.departureTime|pickupTime|startDate"),
                ("预订号", "reservationNumber|reservationId"),
            ],
        ),
    };
    let mut title = pick(v, name_fields);
    if title.is_empty() {
        title = compact(subject, 70);
    }
    let id = pick(v, key_fields);
    let currency = pick(
        v,
        "totalPaymentDue.currency|totalPaymentDue.priceCurrency|priceCurrency|acceptedOffer.priceCurrency",
    );
    let mut lines = Vec::new();
    let mut due = None;
    let state=pick(v,"reservationStatus|orderStatus|paymentStatus|deliveryStatus.name|deliveryStatus|eventStatus").to_lowercase();
    let cancelled = state.contains("cancel")
        || state.contains("refund")
        || state.contains("取消")
        || state.contains("退款");
    let settled = matches!(
        state.rsplit(['/', ':', '#']).next().unwrap_or(""),
        "paymentcomplete"
            | "paid"
            | "paymentpaid"
            | "已支付"
            | "已付款"
            | "已还清"
            | "已结清"
            | "结清"
    );
    if let status = pick(v, "reservationStatus|eventStatus")
        && !status.is_empty()
    {
        lines.push((
            "状态".into(),
            status.rsplit('/').next().unwrap_or("").to_string(),
        ));
    }
    for &(label, path) in fields {
        let mut value = pick(v, path);
        if value.is_empty() {
            continue;
        }
        if matches!(label, "金额" | "应付" | "最低还款") && !currency.is_empty() {
            value = format!("{currency} {value}");
        }
        if matches!(label, "状态" | "进度" | "付款状态") {
            value = value.rsplit('/').next().unwrap_or(&value).into();
        }
        if matches!(label, "截止" | "起飞" | "入住" | "时间") && !cancelled && !settled {
            due = parse_time(&value);
        }
        lines.push((label.to_string(), value));
    }
    if lines.is_empty() && !cancelled && !settled {
        return None;
    }
    let key = format!("{k}:{}", if id.is_empty() { &title } else { &id });
    Some(Card {
        kind: k.into(),
        key,
        title,
        lines,
        due,
        canceled: cancelled,
        settled,
    })
}
pub fn from_json(value: &Value, subject: &str) -> Vec<Card> {
    let mut out = vec![];
    visit(value, subject, &mut out);
    out.truncate(20);
    out
}
fn visit(v: &Value, subject: &str, out: &mut Vec<Card>) {
    if out.len() >= 24 {
        return;
    }
    match v {
        Value::Array(a) => {
            for item in a {
                visit(item, subject, out);
            }
        }
        Value::Object(m) => {
            if let Some(card) = parse_item(v, subject) {
                out.push(card);
            }
            for field in [
                "@graph",
                "mainEntity",
                "itemListElement",
                "partOfOrder",
                "orderDelivery",
            ] {
                if let Some(nested) = m.get(field) {
                    visit(nested, subject, out);
                }
            }
        }
        _ => {}
    }
}
fn microdata(nodes: &[Node], subject: &str, out: &mut Vec<Card>) {
    let mut stack: Vec<(String, Value, String)> = vec![];
    let mut depth = 0;
    let mut scopes = Vec::new();
    let mut texts: Vec<(usize, String, String)> = Vec::new();
    for node in nodes {
        if node.tag.is_empty() {
            if let Some((_, _, text)) = texts.last_mut() {
                text.push_str(&node.text);
            }
            continue;
        }
        if node.end {
            if texts.last().is_some_and(|(d, _, _)| *d == depth)
                && let Some((_, p, t)) = texts.pop()
                && let Some((_, obj, _)) = stack.last_mut()
            {
                obj[p] = json!(t.trim());
            }
            if scopes.last() == Some(&depth) {
                scopes.pop();
                if let Some((prop, value, _)) = stack.pop() {
                    if let Some((_, parent, _)) = stack.last_mut()
                        && !prop.is_empty()
                    {
                        parent[prop] = value;
                    } else {
                        visit(&value, subject, out);
                    }
                }
            }
            depth = depth.saturating_sub(1);
            continue;
        }
        depth += 1;
        let prop = node.attr("itemprop").to_string();
        if node.has("itemscope") || node.has("itemtype") {
            scopes.push(depth);
            stack.push((
                prop,
                json!({"@type":node.attr("itemtype")}),
                node.tag.clone(),
            ));
        } else if !prop.is_empty()
            && let Some((_, obj, _)) = stack.last_mut()
        {
            let val = ["content", "datetime", "href", "value"]
                .iter()
                .map(|a| node.attr(a))
                .find(|v| !v.is_empty());
            if let Some(v) = val {
                obj[prop] = json!(v);
            } else {
                texts.push((depth, prop, String::new()));
            }
        }
    }
}
pub fn extract(html: &str, subject: &str, body: &str) -> Vec<Card> {
    let mut out = Vec::new();
    if !html.is_empty() {
        let nodes = markup::parse(html);
        let mut collect = false;
        for n in &nodes {
            if n.tag == "script" {
                collect = !n.end && n.attr("type").eq_ignore_ascii_case("application/ld+json");
            }
            if collect
                && !n.text.is_empty()
                && n.text.len() < 512000
                && let Ok(value) = serde_json::from_str(&n.text)
            {
                visit(&value, subject, &mut out);
            }
        }
        microdata(&nodes, subject, &mut out);
    }
    if out.is_empty() {
        let mut props = BTreeMap::new();
        for line in body.lines().take(200) {
            if let Some((name, v)) = line.split_once([':', '：']) {
                let (p, t) = match name.trim().to_lowercase().as_str() {
                    "订单编号" | "订单号" | "order number" | "order id" => {
                        ("orderNumber", "Order")
                    }
                    "订单状态" | "order status" => ("orderStatus", "Order"),
                    "商品" | "商品名称" | "product" => ("description", "Order"),
                    "订单金额" | "order total" => ("price", "Order"),
                    "物流状态" | "配送进度" | "delivery status" => {
                        ("deliveryStatus", "ParcelDelivery")
                    }
                    "预计送达" | "estimated delivery" => {
                        ("expectedArrivalUntil", "ParcelDelivery")
                    }
                    "快递单号" | "运单号" | "tracking number" => {
                        ("trackingNumber", "ParcelDelivery")
                    }
                    "账单号" | "invoice number" => ("invoiceNumber", "Invoice"),
                    "应付金额" | "amount due" => ("totalPaymentDue", "Invoice"),
                    "付款截止" | "到期日" | "还款日" | "due date" | "payment due date" => {
                        ("paymentDueDate", "Invoice")
                    }
                    "付款状态" | "支付状态" | "payment status" => {
                        ("paymentStatus", "Invoice")
                    }
                    "币种" | "currency" => ("priceCurrency", "Invoice"),
                    "票号" | "ticket number" => ("ticketNumber", "Ticket"),
                    "航班号" | "flight number" => ("flightNumber", "Flight"),
                    "起飞时间" | "departure time" => ("departureTime", "Flight"),
                    "抵达时间" | "arrival time" => ("arrivalTime", "Flight"),
                    "出发机场" | "departure airport" => ("departureAirport", "Flight"),
                    "到达机场" | "arrival airport" => ("arrivalAirport", "Flight"),
                    "航班状态" | "flight status" => ("reservationStatus", "Flight"),
                    "航站楼" | "terminal" => ("departureTerminal", "Flight"),
                    "酒店" | "酒店名称" | "hotel" => ("name", "LodgingReservation"),
                    "酒店订单号" | "hotel reservation" => {
                        ("reservationNumber", "LodgingReservation")
                    }
                    "酒店地址" | "hotel address" => ("address", "LodgingReservation"),
                    "入住时间" | "酒店入住" | "check-in" => {
                        ("checkinTime", "LodgingReservation")
                    }
                    "退房时间" | "check-out" => ("checkoutTime", "LodgingReservation"),
                    "活动名称" | "event" => ("name", "Ticket"),
                    "活动时间" | "演出时间" | "event time" => ("startDate", "Ticket"),
                    "场地" | "活动地点" | "venue" => ("location", "Ticket"),
                    "座位" | "座位号" | "seat" => ("seatNumber", "Ticket"),
                    "活动状态" | "event status" => ("eventStatus", "Ticket"),
                    _ => continue,
                };
                let entry = props.entry(t).or_insert_with(|| json!({"@type":t}));
                entry[p] = json!(compact(v, 100));
            }
        }
        if props.contains_key("Flight")
            && props
                .get("Ticket")
                .and_then(|t| t.as_object())
                .is_some_and(|t| t.len() == 2 && t.contains_key("seatNumber"))
            && let Some(ticket) = props.remove("Ticket")
            && let Some(seat) = ticket.get("seatNumber")
        {
            props.get_mut("Flight").unwrap()["airplaneSeat"] = seat.clone();
        }
        if let Some(order) = props
            .get("Order")
            .and_then(|o| o.get("orderNumber"))
            .cloned()
            && let Some(parcel) = props.get_mut("ParcelDelivery")
        {
            parcel["partOfOrder"] = json!({"orderNumber":order});
        }
        for obj in props.values() {
            visit(obj, subject, &mut out);
        }
    }
    let mut seen = HashSet::new();
    out.retain(|item| seen.insert(item.key.clone()));
    out.truncate(20);
    out
}

/// Only read event details embedded in a message. Never resolve remote
/// calendars, organizers, attachments or URLs, and never create calendar events.
pub fn ical(raw: &str) -> Vec<Card> {
    let unfolded = raw
        .replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "");
    let mut event = None;
    let mut canceled = false;
    let mut out = Vec::new();
    for line in unfolded.lines().take(12000) {
        let Some((header, value)) = line.split_once(':') else {
            continue;
        };
        let mut params = header.split(';');
        let field = params.next().unwrap_or_default().to_ascii_uppercase();
        let val = compact(
            &value
                .replace("\\n", " ")
                .replace("\\,", ",")
                .replace("\\;", ";"),
            160,
        );
        match (field.as_str(), val.as_str()) {
            ("METHOD", "CANCEL") => canceled = true,
            ("BEGIN", "VEVENT") => {
                event = Some(Card {
                    kind: "活动".into(),
                    canceled,
                    ..Card::default()
                })
            }
            ("END", "VEVENT") => {
                if let Some(mut e) = event.take()
                    && !e.key.is_empty()
                    && (e.canceled || !e.lines.is_empty())
                {
                    if e.title.is_empty() {
                        e.title = "活动通知".into();
                    }
                    if e.canceled {
                        e.due = None;
                    }
                    out.push(e);
                }
                if out.len() >= 20 {
                    break;
                }
            }
            _ => {
                let Some(e) = &mut event else {
                    continue;
                };
                match field.as_str() {
                    "UID" => e.key = format!("活动:{val}"),
                    "SUMMARY" => e.title = val,
                    "LOCATION" => e.lines.push(("场地".into(), val)),
                    "STATUS" => {
                        e.canceled |= val == "CANCELLED";
                        e.lines.push(("状态".into(), val));
                    }
                    "DTSTART" | "DTEND" => {
                        let zone = if val.ends_with('Z') {
                            "UTC"
                        } else {
                            params
                                .filter_map(|p| p.split_once('='))
                                .find(|(k, _)| k.eq_ignore_ascii_case("TZID"))
                                .map_or("", |(_, v)| v.trim_matches('"'))
                        };
                        let t = val.trim_end_matches('Z');
                        let t = if t.len() == 8 {
                            format!("{t}T090000")
                        } else {
                            t.to_string()
                        };
                        let timestamp = crate::native::ical_time(&t, zone);
                        let start = field == "DTSTART";
                        if start {
                            e.due = timestamp;
                        }
                        let text = timestamp
                            .and_then(|ts| DateTime::from_timestamp(ts, 0))
                            .map_or_else(
                                || format!("{val} {zone}"),
                                |t| {
                                    t.with_timezone(&Local)
                                        .format("%Y-%m-%d %H:%M %:z")
                                        .to_string()
                                },
                            );
                        e.lines
                            .push((if start { "时间" } else { "结束" }.into(), text));
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

impl Card {
    pub fn scope(&mut self, sender: &str, uid: &str) {
        let issuer = crate::model::email(sender).rsplit_once('@').map_or_else(
            || uid.to_string(),
            |(_, domain)| domain.to_ascii_lowercase(),
        );
        self.key.push('@');
        self.key.push_str(&issuer);
    }
    // A cancellation can be a short notice with no itinerary and a paid
    // invoice can omit the original amount. Keep the newer status authoritative.
    pub fn fill_missing(&mut self, older: &Self) {
        if self.key != older.key {
            return;
        }
        if !self
            .lines
            .iter()
            .any(|(k, _)| matches!(k.as_str(), "状态" | "进度" | "付款状态"))
            && !self.canceled
            && !self.settled
        {
            self.canceled = older.canceled;
            self.settled = older.settled;
        }
        if self.settled || self.canceled {
            self.due = None;
        } else if self.due.is_none()
            && !self
                .lines
                .iter()
                .any(|(k, _)| matches!(k.as_str(), "时间" | "起飞" | "入住" | "截止"))
        {
            self.due = older.due;
        }
        for (label, text) in &older.lines {
            if !self.lines.iter().any(|(k, _)| k == label)
                && !((self.canceled || self.settled)
                    && matches!(label.as_str(), "状态" | "进度" | "付款状态"))
            {
                self.lines.push((label.clone(), text.clone()));
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invoice_and_reservation() {
        let html = r#"<script type="application/ld+json">[{"@type":"Invoice","invoiceNumber":"51","paymentDueDate":"2027-01-30","totalPaymentDue":{"currency":"CNY","value":17}}, {"@type":"FlightReservation","reservationId":"ABC","reservationFor":{"flightNumber":"427","departureTime":"2027-01-20T12:34:00+08:00"}},{"@type":"Order","orderNumber":"2","orderStatus":"OrderCancelled"}]</script>"#;
        let cards = extract(html, "订单通知", "");
        assert_eq!(cards.len(), 3);
        assert!(cards[0].due.is_some());
        assert_eq!(cards[0].lines[1].1, "CNY 17");
        assert_eq!(cards[1].kind, "航班");
        assert!(cards[2].canceled);
    }
    #[test]
    fn parcel_microdata_and_plain() {
        let cards = extract(
            r#"<div itemscope itemtype="https://schema.org/ParcelDelivery"><meta itemprop="trackingNumber" content="MG-41"><span itemprop="deliveryStatus">派送中</span></div>"#,
            "包裹",
            "",
        );
        assert_eq!(cards[0].key, "包裹:MG-41");
        assert_eq!(cards[0].lines[1].1, "派送中");
        assert_eq!(extract("", "预订", "票号：T001")[0].key, "活动:T001");
        assert_eq!(extract("", "预订", "酒店入住：2027-01-01")[0].kind, "住宿");
    }
}
