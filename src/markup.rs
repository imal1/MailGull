use crate::{model::compact, native};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Node {
    pub tag: String,
    pub text: String,
    pub end: bool,
    pub attrs: BTreeMap<String, String>,
}
impl Node {
    pub fn attr(&self, name: &str) -> &str {
        self.attrs.get(name).map_or("", String::as_str)
    }
    pub fn has(&self, name: &str) -> bool {
        self.attrs.contains_key(name)
    }
}
pub fn parse(input: &str) -> Vec<Node> {
    native::document(input)
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
pub fn safe_html(src: &str, images: &BTreeMap<String, String>) -> String {
    let mut out = String::from(
        "<!doctype html><html><head><meta charset=utf-8><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'; frame-src 'none'\"><style>body{font:15px/1.6 -apple-system,sans-serif;max-width:780px;margin:25px auto;padding:16px;overflow-wrap:anywhere;color:#242830}img,table{max-width:100%;height:auto}blockquote{margin-left:8px;padding-left:16px;border-left:3px solid #d4dae4;color:#5a6373}pre{white-space:pre-wrap}td,th{padding:4px}a{color:#1758bb}</style></head><body>",
    );
    let mut skip = 0;
    for node in parse(src) {
        let tag = node.tag.as_str();
        if matches!(
            tag,
            "script"
                | "style"
                | "head"
                | "iframe"
                | "object"
                | "svg"
                | "math"
                | "template"
                | "noscript"
                | "form"
        ) {
            if node.end {
                skip = (skip - 1i32).max(0)
            } else {
                skip += 1
            }
            continue;
        }
        if skip != 0 {
            continue;
        }
        if tag.is_empty() {
            out.push_str(&escape(&node.text));
            continue;
        }
        if tag == "img" && !node.end {
            let alt = escape(node.attr("alt"));
            if let Some(cid) = node.attr("src").strip_prefix("cid:")
                && let Some(data) = images.get(cid)
            {
                out.push_str(&format!("<img alt=\"{alt}\" src=\"{}\">", escape(data)));
            } else if !alt.is_empty() {
                out.push_str(&format!("【{alt}】"));
            }
            continue;
        }
        if !matches!(
            tag,
            "div"
                | "p"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "strong"
                | "b"
                | "i"
                | "u"
                | "em"
                | "s"
                | "small"
                | "br"
                | "hr"
                | "pre"
                | "code"
                | "span"
                | "a"
                | "blockquote"
                | "ol"
                | "ul"
                | "li"
                | "dl"
                | "dd"
                | "dt"
                | "table"
                | "thead"
                | "tbody"
                | "tfoot"
                | "tr"
                | "td"
                | "th"
                | "sub"
                | "sup"
                | "center"
        ) {
            continue;
        }
        if node.end {
            if !matches!(tag, "br" | "hr") {
                out.push_str(&format!("</{tag}>"));
            }
        } else {
            out.push('<');
            out.push_str(tag);
            if tag == "a"
                && let Ok(u) = url::Url::parse(node.attr("href"))
                && u.scheme() == "https"
                && u.username().is_empty()
                && u.password().is_none()
            {
                out.push_str(&format!(
                    " href=\"{}\" rel=\"noreferrer noopener\"",
                    escape(u.as_str())
                ));
            }
            if matches!(tag, "td" | "th") {
                for a in ["colspan", "rowspan"] {
                    if let Ok(n) = node.attr(a).parse::<u8>()
                        && n <= 16
                    {
                        out.push_str(&format!(" {a}=\"{n}\""));
                    }
                }
            }
            out.push('>');
        }
    }
    out.push_str("</body></html>");
    out
}

#[derive(Debug, Clone, Default)]
pub struct AmpField {
    pub name: String,
    pub label: String,
    pub kind: String,
    pub required: bool,
    pub value: String,
    pub choices: Vec<String>,
    pub min: String,
    pub max: String,
    pub limit: Option<usize>,
    pub min_len: Option<usize>,
}
impl AmpField {
    pub fn invalid(&self) -> Option<&'static str> {
        let value = self.value.trim();
        if value.is_empty() {
            return self.required.then_some("请填写必填项");
        }
        let chars = value.chars().count();
        if chars > self.limit.unwrap_or(4096) {
            return Some("超出允许的最大长度");
        }
        if chars < self.min_len.unwrap_or(0) {
            return Some("未达到最小长度");
        }
        match self.kind.as_str() {
            "number" => {
                let Some(number) = value.parse::<f64>().ok().filter(|n| n.is_finite()) else {
                    return Some("请输入数字");
                };
                if self.min.parse::<f64>().is_ok_and(|v| number < v)
                    || self.max.parse::<f64>().is_ok_and(|v| number > v)
                {
                    return Some("数字超出范围");
                }
            }
            "email" if !crate::mime::validate_address(value) => return Some("请输入有效邮箱"),
            "date" => {
                let date = |s: &str| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d");
                let Ok(t) = date(value) else {
                    return Some("请输入 YYYY-MM-DD 格式日期");
                };
                if date(&self.min).is_ok_and(|v| t < v) || date(&self.max).is_ok_and(|v| t > v) {
                    return Some("日期超出范围");
                }
            }
            "radio" | "select" if !self.choices.iter().any(|v| v == value) => {
                return Some("请选择有效选项");
            }
            _ => {}
        }
        None
    }
    pub fn cycle(&mut self) {
        if self.choices.is_empty() {
            return;
        }
        let next = self
            .choices
            .iter()
            .position(|v| v == &self.value)
            .map_or(0, |i| (i + 1) % self.choices.len());
        self.value = self.choices[next].clone();
    }
}
#[derive(Debug, Clone, Default)]
pub struct Amp {
    pub fields: Vec<AmpField>,
    pub panels: Vec<(String, String)>,
    pub needs_network: bool,
    pub slides: Vec<String>,
    pub slide: usize,
    pub limited: bool,
}
impl Amp {
    pub fn decode(source: &str) -> Self {
        let mut result = Self::default();
        if source.is_empty() || source.len() > 512000 {
            return result;
        }
        let nodes = parse(source);
        let mut last_label = String::new();
        let mut capture = "";
        let mut skip = 0usize;
        let mut selected = false;
        let mut carousel = false;
        let mut choices = String::new();
        let mut option_value = String::new();
        let mut in_select = false;
        for n in nodes {
            let k = n.tag.as_str();
            if matches!(
                k,
                "head" | "style" | "script" | "template" | "iframe" | "svg" | "object" | "noscript"
            ) {
                if n.end {
                    skip = skip.saturating_sub(1);
                } else {
                    skip += 1;
                }
                continue;
            }
            if skip > 0 {
                continue;
            }
            if n.end {
                if k == "option"
                    && capture == "option"
                    && in_select
                    && let Some(f) = result.fields.last_mut()
                    && f.kind == "select"
                    && f.choices.len() < 60
                {
                    let label = compact(
                        if choices.trim().is_empty() {
                            &option_value
                        } else {
                            &choices
                        },
                        100,
                    );
                    if !label.is_empty() && !option_value.is_empty() {
                        if selected || f.choices.is_empty() {
                            f.value = label.clone();
                        }
                        f.choices.push(label);
                    } else if f.choices.is_empty() {
                        f.choices.push(String::new());
                    }
                }
                if k == "select" {
                    in_select = false;
                }
                if k == "amp-carousel" {
                    carousel = false;
                }
                if matches!(
                    k,
                    "label" | "option" | "textarea" | "section" | "amp-carousel"
                ) {
                    capture = "";
                }
                if matches!(k, "h1" | "h2" | "h3" | "h4") && capture == "heading" {
                    capture = "panel";
                }
                continue;
            }
            if carousel {
                let detail = match k {
                    "" => n.text.as_str(),
                    "amp-img" | "img" => n.attr("alt"),
                    _ => "",
                };
                if !detail.trim().is_empty() && result.slides.len() < 24 {
                    result.slides.push(compact(detail, 360));
                }
                continue;
            }
            match k {
                "form" => result.needs_network |= n.has("action-xhr") || n.has("action"),
                "amp-list" | "amp-img" | "img" | "amp-anim" => result.needs_network = true,
                "label" => {
                    last_label.clear();
                    capture = "label";
                }
                "input" | "select" | "textarea" if !n.has("disabled") => {
                    if result.fields.len() >= 30 {
                        result.limited = true;
                        continue;
                    }
                    let kind = if k == "input" {
                        match n.attr("type") {
                            "" => "text",
                            v => v,
                        }
                    } else {
                        k
                    };
                    if !matches!(
                        kind,
                        "text"
                            | "number"
                            | "email"
                            | "date"
                            | "textarea"
                            | "select"
                            | "checkbox"
                            | "radio"
                    ) {
                        result.limited |= !matches!(kind, "hidden" | "submit" | "button" | "reset");
                        continue;
                    }
                    let name = compact(n.attr("name"), 72);
                    let label = [
                        n.attr("aria-label"),
                        &last_label,
                        n.attr("placeholder"),
                        &name,
                    ]
                    .into_iter()
                    .find(|s| !s.trim().is_empty())
                    .unwrap_or("文本");
                    let mut field = AmpField {
                        label: compact(label, 80),
                        name: name.clone(),
                        kind: kind.into(),
                        required: n.has("required"),
                        value: n.attr("value").chars().take(2048).collect(),
                        min: n.attr("min").into(),
                        max: n.attr("max").into(),
                        limit: n
                            .attr("maxlength")
                            .parse::<usize>()
                            .ok()
                            .map(|v| v.min(4096)),
                        min_len: n.attr("minlength").parse().ok(),
                        ..Default::default()
                    };
                    if kind == "checkbox" {
                        field.value = if n.has("checked") {
                            "yes".into()
                        } else {
                            String::new()
                        };
                    }
                    if kind == "radio" {
                        let choice = compact(
                            if n.attr("value").is_empty() {
                                label
                            } else {
                                n.attr("value")
                            },
                            100,
                        );
                        if let Some(other) = result
                            .fields
                            .iter_mut()
                            .find(|f| !name.is_empty() && f.kind == "radio" && f.name == name)
                        {
                            other.required |= field.required;
                            if other.choices.len() < 60 {
                                if n.has("checked") {
                                    other.value = choice.clone();
                                }
                                other.choices.push(choice);
                            }
                            last_label.clear();
                            capture = "";
                            continue;
                        }
                        field.value = if n.has("checked") {
                            choice.clone()
                        } else {
                            String::new()
                        };
                        field.choices.push(choice);
                    }
                    in_select = kind == "select";
                    result.fields.push(field);
                    last_label.clear();
                    capture = if k == "textarea" { "textarea" } else { "" };
                }
                "option" if in_select && !n.has("disabled") => {
                    selected = n.has("selected");
                    option_value = if n.has("value") {
                        compact(n.attr("value"), 100)
                    } else {
                        "default".into()
                    };
                    choices.clear();
                    capture = "option";
                }
                "amp-carousel" => carousel = true,
                "section" if result.panels.len() < 20 => {
                    result.panels.push((String::new(), String::new()));
                    capture = "panel";
                }
                "h1" | "h2" | "h3" | "h4" if capture == "panel" => capture = "heading",
                "" => match capture {
                    "label" => last_label.push_str(&n.text),
                    "option" => choices.push_str(&n.text),
                    "textarea" => {
                        if let Some(f) = result.fields.last_mut() {
                            f.value.push_str(&n.text);
                        }
                    }
                    "heading" => {
                        if let Some(p) = result.panels.last_mut() {
                            p.0.push_str(n.text.trim());
                        }
                    }
                    "panel" => {
                        if let Some(p) = result.panels.last_mut() {
                            p.1.push_str(&n.text);
                        }
                    }
                    _ => {}
                },
                _ if k.starts_with("amp-")
                    && !matches!(
                        k,
                        "amp-accordion" | "amp-fit-text" | "amp-layout" | "amp-timeago"
                    ) =>
                {
                    result.limited = true
                }
                _ => {}
            }
        }
        for (i, (title, detail)) in result.panels.iter_mut().enumerate() {
            *title = if title.trim().is_empty() {
                format!("详情 {}", i + 1)
            } else {
                compact(title, 100)
            };
            *detail = compact(detail, 2048);
        }
        result
    }
    pub fn validate(&self) -> Result<(), String> {
        for field in &self.fields {
            if let Some(reason) = field.invalid() {
                return Err(format!("{} · {reason}", field.label));
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hostile_html() {
        let src = r#"<html><head><script>alert("leak")</script></head><body onload="danger()"><div style="background:url(https://evil.test)">好消息 <img src="https://evil.test/x"><script>alert(42)</script><a href="javascript:danger()">跳转</a><form action="file:///x">x</form><p>正文</p></div></body></html>"#;
        let rendered = safe_html(src, &BTreeMap::new());
        for attack in [
            "<script",
            "evil.test",
            "javascript:",
            "<form",
            "danger()",
            "alert(42)",
        ] {
            assert!(!rendered.contains(attack), "{attack}");
        }
        assert!(rendered.contains("好消息"));
        assert!(rendered.contains("正文"));
    }
    #[test]
    fn grouped_options_and_constraints() {
        let mut a = Amp::decode(
            r#"<form><input type="radio" value="上午" name="time" required><input type="radio" name="time" value="下午"><input type="number" min="2" max="3" value="4"><select><option>一</option><option selected>二</option></select><input type=password name=x><input name="name" maxlength="2" value="海鸥"></form><amp-carousel><amp-img alt="第一页"></amp-img><div>下一页</div></amp-carousel>"#,
        );
        assert_eq!(a.fields.len(), 4);
        assert!(a.limited);
        assert_eq!(a.slides, ["第一页", "下一页"]);
        assert_eq!(a.fields[0].choices, ["上午", "下午"]);
        assert_eq!(a.fields[2].value, "二");
        assert!(a.validate().is_err());
        a.fields[0].cycle();
        a.fields[0].cycle();
        assert_eq!(a.fields[0].value, "下午");
        for invalid in ["4", "NaN", "-2"] {
            a.fields[1].value = invalid.into();
            assert!(a.validate().is_err());
        }
        a.fields[1].value = "3".into();
        assert!(a.validate().is_ok());
        a.fields[3].value.push('3');
        assert!(a.validate().is_err());
    }
    #[test]
    fn local_amp() {
        let mut a = Amp::decode(
            r#"<html amp4email><body><form method="post" action-xhr="https://bad.test"><label>收件人</label><input type="email" name="email" required><input type="hidden" name="tracking"><select name="size"><option>小号</option><option>大号</option></select></form><amp-accordion><section><h3>说明</h3><div>示例</div></section></amp-accordion></body></html>"#,
        );
        assert_eq!(a.fields.len(), 2);
        assert!(a.needs_network);
        assert!(a.validate().is_err());
        a.fields[0].value = "a@example.test".into();
        assert!(a.validate().is_ok());
        assert_eq!(a.fields[1].choices, ["小号", "大号"]);
        assert_eq!(a.panels[0].0, "说明");
    }
}
