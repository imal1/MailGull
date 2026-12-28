use anyhow::Result;
use mailgull::{cards, model::*, store::Store};
pub(super) const ACCOUNT: &str = "fixture@example.test";

pub(super) fn populate(db: &Store) -> Result<()> {
    if db.get("sample")?.is_some() {
        return Ok(());
    }
    let examples = [
        (
            "林知夏",
            "产品设计周报 · 第 42 期",
            "今天整理了收件箱和搜索的设计稿，附件里有完整的交互说明。明天下午一起过一下？",
            "",
            "项目 / 设计",
        ),
        (
            "陈思远",
            "周五的评审时间已确认",
            "这次我们先看 Mac 端的阅读体验。会前请确认两件事，列表密度和字体大小。",
            "",
            "工作",
        ),
        (
            "云端出行",
            "行程已确认 · 上海虹桥 → 成都天府",
            "你的行程已确认，建议提前两小时到达机场。请带好有效证件。",
            "",
            "旅行",
        ),
        (
            "夏川",
            "Re: 关于下个版本的几个细节",
            "我也很喜欢浅蓝底的版本。你说的两个交互已经处理了，请再看一下。",
            "",
            "工作",
        ),
        (
            "一周设计精选",
            "本周灵感 · 从细节看信息设计",
            "本期我们挑选了几个在信息密度与留白之间取得平衡的设计案例。",
            "",
            "",
        ),
        (
            "城市书店",
            "你订购的《设计的故事》已发货",
            "包裹已交由快递公司。运单号可在邮件卡片查看。",
            "",
            "生活",
        ),
        (
            "周逸",
            "周日去骑行吗？",
            "沿江的小路已经修好了，我们可以从滨江公园集合，顺路找家咖啡店。",
            "",
            "生活",
        ),
        (
            "财务团队",
            "本月报销通知与电子发票",
            "报销单已审核，电子发票详见附件。请在本周五前确认。",
            "",
            "工作",
        ),
        (
            "宁远影展",
            "周末影展 · 电子票已出票",
            "感谢参与本周末的影展。放映厅在二楼，凭邮件里的电子票入场。",
            "",
            "生活",
        ),
        (
            "方洁",
            "品牌色与图标更新",
            "新图标已完成，蓝色调整得更明亮了。可以安排一次小范围体验。",
            "",
            "项目 / 设计",
        ),
        (
            "山海酒店",
            "入住确认 · 海景大床房",
            "期待与你在海边相遇。酒店地址与确认编号详见预订信息。",
            "",
            "旅行",
        ),
        (
            "体验小组",
            "下次用户访谈的时间选择",
            "请在本机试填下方表单，不会向外部提交信息。",
            "",
            "工作",
        ),
        (
            "城市水务",
            "本月账单已出",
            "请在到期前缴费。如已支付，请忽略这封通知。",
            "",
            "生活",
        ),
        (
            "Open Studio",
            "新朋友关注了你的作品",
            "你分享的城市摄影作品获得了新的关注。",
            "CATEGORY_SOCIAL",
            "",
        ),
        (
            "来信商店",
            "周末好物 · 新品上市",
            "春夏系列上线，看看本期精选。",
            "CATEGORY_PROMOTIONS",
            "",
        ),
        (
            "构建机器人",
            "MailGull 版本构建成功",
            "所有测试已通过，可以查看本次构建详情。",
            "CATEGORY_UPDATES",
            "工作",
        ),
        (
            "Rust 讨论组",
            "异步界面和消息队列",
            "新讨论主题，如何避免在主线程执行复杂计算？",
            "CATEGORY_FORUMS",
            "工作",
        ),
    ];
    let base = now() - 180;
    let date = (chrono::Local::now() + chrono::Days::new(6))
        .format("%Y-%m-%d")
        .to_string();
    db.transaction(|db|{
        db.save_settings(&Settings::with_account(ACCOUNT))?;
        for (i,tag) in ["工作","生活","旅行","项目 / 设计"].iter().enumerate(){
            db.conn.execute("INSERT OR IGNORE INTO label_defs VALUES(?1,?2,?3)",rusqlite::params![format!("local:{i}"),tag,["#2979d8","#41855a","#994ec9","#d27a24"][i]])?;
        }
        for i in 0..87{
            let ix=i%examples.len();
            let (sender,title,body,category,tag)=examples[ix];
            let uid=format!("local:fixture-{i}");
            let mut labels=vec!["INBOX".to_string()];
            if !category.is_empty(){labels.push(category.into());}
            if !tag.is_empty(){let n=["工作","生活","旅行","项目 / 设计"].iter().position(|t|*t==tag).unwrap();labels.push(format!("local:{n}"));}
            if matches!(i,0|1|3|5|8|12|13|15)||i%11==0 {labels.push("UNREAD".into());}
            if matches!(i,0|4|7|14)||i%19==0{labels.push("STARRED".into());}
            if i%5==0{labels.push("IMPORTANT".into());}
            let subject=if i<examples.len(){title.to_string()}else{format!("{title} · {}",i/examples.len()+1)};
            let mut m=Message{uid:uid.clone(),thread:uid,from:format!("{sender} <person{ix}@example.test>"),to:ACCOUNT.into(),subject,
                text:format!("{body}\n\n祝好，\n{sender}"),labels,ts:base-[0,360,1140,2100,3590,4600,5160,6300,7500,8220,9190,11000,13720,18000,20000,21000,23200][ix]-86400*(i/examples.len())as i64,
                rfc_id:format!("mail-{i}@example.test"),..Default::default()};
            if matches!(ix,0|7){
                let data=if ix==0{"MailGull · 交互评审\n\n收件箱、阅读窗格、撰写、搜索"}else{"测试电子发票\n本月费用 ¥238.50"};
                m.parts.push(Part{name:if ix==0{"交互说明.txt".into()}else{"电子发票.txt".into()},mime:"text/plain".into(),size:data.len(),data:data.as_bytes().to_vec(),..Part::default()});
            }
            if matches!(ix,4|14){m.headers.insert("list-unsubscribe".into(),"<mailto:unsubscribe@example.test>".into());}
            let item=match ix{
                2=>serde_json::json!({"@type":"FlightReservation","reservationNumber":"MG587","reservationFor":{"flightNumber":"MG 587","departureAirport":"上海虹桥","arrivalAirport":"成都天府","departureTime":format!("{date}T08:15:00+08:00"),"arrivalTime":format!("{date}T11:30:00+08:00")}}),
                5=>serde_json::json!({"@type":"ParcelDelivery","trackingNumber":"MG861101","carrier":{"name":"城市速运"},"deliveryStatus":"运输中","partOfOrder":{"@type":"Order","orderNumber":"B3901","price":"56.00","priceCurrency":"CNY"}}),
                8=>serde_json::json!({"@type":"EventReservation","reservationNumber":"MG202","reservationFor":{"name":"宁远影展","startDate":format!("{date}T19:30:00+08:00"),"location":{"name":"城市影院 2 厅"}},"reservedTicket":{"ticketedSeat":{"seatNumber":"5 排 9 座"}}}),
                10=>serde_json::json!({"@type":"LodgingReservation","reservationId":"MG21","reservationFor":{"name":"山海酒店"},"checkinTime":date}),
                12=>serde_json::json!({"@type":"Invoice","invoiceNumber":"B201","paymentDueDate":date,"totalPaymentDue":{"currency":"CNY","value":"86.00"}}),
                _=>serde_json::Value::Null,
            };
            if ix==11{m.amp=r#"<html amp4email><body><form><label>你的称呼</label><input name="guest" required><label>可用时间</label><select name="time"><option>周四下午</option><option>周五上午</option></select></form><amp-accordion><section><h3>访谈说明</h3><p>预计 30 分钟，随时可以退出。</p></section></amp-accordion></body></html>"#.into();}
            m.html=format!("<html><head><script type='application/ld+json'>{item}</script></head><body><h2>{title}</h2><p>{body}</p><p>祝好，<br>{sender}</p></body></html>");
            m.cards=cards::extract(&m.html,&m.subject,&m.text);
            m.size=(m.html.len()+m.text.len()+512) as u64;
            db.upsert(&m)?;
            if i==3{
                m.uid.push_str("-prev");m.ts-=3700;m.from="我 <fixture@example.test>".into();m.to="夏川 <person3@example.test>".into();
                m.labels=vec!["SENT".into()];m.text="两个地方想听听你的意见，尤其是第一版和浅蓝底的区别。".into();m.html.clear();m.rfc_id="prev@example.test".into();db.upsert(&m)?;
            }
        }
        db.set("sample","1")
    })
}
