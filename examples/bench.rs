use anyhow::{Result, ensure};
use mailgull::{
    model::*,
    search::{Index, Sort},
    store::Store,
};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Instant};

fn timing(mut v: Vec<f64>) -> Value {
    v.sort_by(f64::total_cmp);
    let q = |p: f64| v[(v.len() as f64 * p).ceil() as usize - 1];
    json!({"n":v.len(),"p50":q(0.5),"p95":q(0.95),"p99":q(0.99),"max":v.last()})
}
fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.
}
fn main() -> Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    let n = args
        .get(1)
        .map(|s| s.parse())
        .transpose()?
        .unwrap_or(100000usize);
    let path = PathBuf::from("target").join(format!("perf-{n}.sqlite"));
    let mut db = Store::open(&path)?;
    let existing = db.ids("SELECT count(*) FROM mail", [])?[0] as usize;
    if existing == 0 {
        db.set("fixture", "mixed-v2")?;
        db.save_settings(&Settings::with_account("mailgull@example.test"))?;
        for i in 0..40 {
            db.conn.execute(
                "INSERT OR IGNORE INTO label_defs(uid,name,color) VALUES(?,?,?)",
                rusqlite::params![format!("local:team{i}"), format!("项目/团队{i}"), "#285bac"],
            )?;
        }
    }
    ensure!(
        db.get("fixture")?.as_deref() == Some("mixed-v2"),
        "请保留旧的测试数据，并用空目录创建新版本合成数据"
    );
    if existing < n {
        let start = Instant::now();
        let base = now();
        for from in (existing..n).step_by(1000) {
            db.transaction(|db|{
                for i in from..n.min(from+1000) {
                    let mut labels=vec!["INBOX".into()];
                    if i%4==0{labels.push("UNREAD".into());}
                    if i%17==0{labels.push("IMPORTANT".into());}
                    if i%43==0{labels.push("STARRED".into());}
                    if i%7==0{labels.push("CATEGORY_UPDATES".into());}
                    if i%3==0{labels.push(format!("local:team{}",i%40));}
                    let mut headers = std::collections::BTreeMap::from([
                        ("delivered-to".into(),"mailgull@example.test".into()),
                        ("x-project".into(),format!("team-{:03}", i%137)),
                    ]);
                    if i%3==0 {
                        headers.insert("list-id".into(),format!("<team{}.example.test>",i%40));
                    }
                    let title=["项目进展 review","本月电子发票 invoice","产品方案评审","会议纪要 meeting notes","旅行行程通知","Design feedback","账单提醒","订单已送达","Follow up"][i%9];
                    let text=format!("您好，关于 {title} 编号 MG-{i}。This message is synthetic. 本月资料已经更新，本次活动的付款凭证与明细请查看附件。 Please confirm project delivery status and respond to this message. 本周将在上海进行产品体验评审，包含测试结果、工作记录、计划清单。 We have updated the proposal. 文件号 {i} team{} {}",i%137, if i%79==0{"报销材料已补齐"}else{""});
                    let m=Message{uid:format!("mg{i}"),thread:format!("th{}",i/3),ts:base-127*i as i64,size:(1000+i%10000)as u64,
                        from:format!("测试成员 {} <member{}@example.test>",i%512,i%512),to:"mailgull@example.test".into(),
                        subject:format!("{title} #{}",i/3),rfc_id:format!("notice{i}@example.test"),text,labels,headers,
                        parts:if i%13==0{vec![Part{name:format!("清单-{i}.pdf"),mime:"application/pdf".into(),..Default::default()}]}else{vec![]},..Default::default()};
                    db.upsert(&m)?;
                }Ok(())
            })?;
        }
        eprintln!(
            "Built {n} messages in {:.1}s",
            start.elapsed().as_secs_f64()
        );
    }
    if existing < n
        || db.get("frequent_through")?.is_none()
        || args.iter().any(|v| v == "--optimize")
    {
        let compaction = Instant::now();
        let compacted = db.optimize_search()?;
        db.set("fixture_compacted", if compacted { "yes" } else { "no" })?;
        eprintln!("Post-import compaction {compacted}");
        db.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        eprintln!(
            "Index maintenance {:.1}s",
            compaction.elapsed().as_secs_f64()
        );
    }
    drop(db);
    let t = Instant::now();
    let db = Store::open(&path)?;
    let mut engine = Index::load(&db)?;
    let load = ms(t);
    ensure!(engine.mail_count() == n);
    let queries = [
        "本月",
        "发票",
        "is:unread",
        "has:attachment filename:pdf",
        "subject:review",
        "from:member42",
        "报销材料",
        "\"project delivery\"",
        "in:inbox -is:starred",
        "{from:member42 from:member20}",
        "category:updates",
        "is:important 付款",
        "team12",
        "本月电子发票",
        "after:2020/01/01",
    ];
    let mut times = Vec::new();
    let mut cold = Vec::new();
    let mut values = Vec::new();
    for (j, q) in queries.iter().enumerate() {
        let mut data = vec![];
        let mut first = 0.;
        for iteration in 0..41 {
            let time = Instant::now();
            let result = engine.page(
                &db,
                q,
                if (j + iteration) % 2 == 0 {
                    Sort::Recent
                } else {
                    Sort::Relevant
                },
                0,
                50,
            )?;
            let elapsed = ms(time);
            ensure!(result.rows.len() == 50, "{q}: {} rows", result.rows.len());
            if iteration == 0 {
                cold.push(elapsed);
                first = elapsed;
            } else {
                times.push(elapsed);
                data.push(elapsed);
            }
        }
        values.push(json!({"q":q,"first":first,"times":timing(data)}));
    }
    let (terms, mask_bytes): (usize, usize) = db.conn.query_row(
        "SELECT count(*),coalesce(sum(length(hits)),0) FROM frequent_terms",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let report = json!({"frequent_terms":terms,"frequent_bytes":mask_bytes,"records":n,"threads":db.ids("SELECT count(*) FROM threads",[])?[0],"fixture":"mixed-v2","compacted":db.get("fixture_compacted")?.as_deref()==Some("yes"),"unit":"ms","load":load,"first":timing(cold),"warm":timing(times),"queries":values,"scope":"query to 50 fully populated conversation rows, excluding GPUI paint"});
    std::fs::create_dir_all("reports")?;
    std::fs::write(
        "reports/engine.json",
        serde_json::to_string_pretty(&report)?,
    )?;
    println!("{}", report["warm"]);
    Ok(())
}
