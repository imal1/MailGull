use mailgull::markup::safe_html;
use std::collections::BTreeMap;

// Only synthetic text and a random loopback port reach the hidden WebKit test.
fn main() {
    let port = std::env::args().nth(1).unwrap().parse::<u16>().unwrap();
    let remote = format!("http://127.0.0.1:{port}");
    let input = format!(
        r#"<!doctype html><html>
      <head><meta http-equiv="refresh" content="0;url={remote}/reload">
        <link rel="stylesheet" href="{remote}/file.css">
        <style>body{{background:url({remote}/css)}}</style>
      </head><body onload="fetch('{remote}/event')">
        <p>费用已报销 <strong>MG-8071</strong></p>
        <img src="cid:logo" alt="本机图片">
        <img src="{remote}/tracker" srcset="{remote}/big 2x" alt="外部图片">
        <a href="javascript:void(0)">错误链接</a>
        <a href="https://127.0.0.1:{port}/example">核对详情</a>
        <svg><image href="{remote}/svg"/></svg>
        <form method="POST" action="{remote}/post"><input value="not sent"></form>
        <iframe src="{remote}/frame"></iframe>
        <script>document.body.textContent='script ran'; fetch('{remote}/script')</script>
      </body></html>"#
    );
    let images = BTreeMap::from([(
        "logo".into(),
        "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==".into(),
    )]);
    let safe = safe_html(&input, &images);
    assert!(!safe.contains(&remote));
    assert!(!safe.contains("javascript:"));
    assert!(safe.contains("MG-8071"));
    println!("{safe}");
}
