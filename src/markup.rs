use crate::{model::compact, native};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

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

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct RenderOptions<'a> {
    pub msg_id: i64,
    pub cid_data: &'a BTreeMap<String, String>,
    pub cid_known: Option<&'a BTreeSet<String>>,
    pub allow_remote_images: bool,
    pub remote_token: &'a str,
    pub dark: bool,
    pub shadow: bool,
}

#[derive(Debug, Default, Clone)]
pub struct RenderedHtml {
    pub html: String,
    pub blocked_remote_images: usize,
    pub has_remote_images: bool,
}

fn is_dropped_subtree(tag: &str) -> bool {
    matches!(
        tag,
        "script"
            | "iframe"
            | "frame"
            | "frameset"
            | "object"
            | "embed"
            | "applet"
            | "svg"
            | "math"
            | "template"
            | "noscript"
            | "form"
            | "input"
            | "textarea"
            | "button"
            | "select"
            | "option"
            | "base"
            | "meta"
            | "link"
            | "audio"
            | "video"
            | "canvas"
            | "title"
            | "portal"
    )
}

fn is_allowed_tag(tag: &str) -> bool {
    matches!(
        tag,
        "div"
            | "p"
            | "span"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "aside"
            | "nav"
            | "figure"
            | "figcaption"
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
            | "strike"
            | "del"
            | "ins"
            | "mark"
            | "small"
            | "big"
            | "font"
            | "center"
            | "br"
            | "hr"
            | "pre"
            | "code"
            | "kbd"
            | "samp"
            | "blockquote"
            | "q"
            | "cite"
            | "abbr"
            | "address"
            | "ol"
            | "ul"
            | "li"
            | "dl"
            | "dd"
            | "dt"
            | "table"
            | "caption"
            | "colgroup"
            | "col"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "td"
            | "th"
            | "sub"
            | "sup"
            | "a"
            | "details"
            | "summary"
            | "wbr"
    )
}

fn is_void_tag(tag: &str) -> bool {
    matches!(tag, "br" | "hr" | "col" | "wbr")
}

fn strip_css_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some((before, after)) = rest.split_once("/*") {
        out.push_str(before);
        match after.split_once("*/") {
            Some((_, tail)) => rest = tail,
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

fn safe_remote_url(raw: &str) -> Option<String> {
    let u = url::Url::parse(raw.trim()).ok()?;
    if matches!(u.scheme(), "https" | "http")
        && u.has_host()
        && u.username().is_empty()
        && u.password().is_none()
        && u.as_str().len() <= 4096
    {
        Some(u.into())
    } else {
        None
    }
}

fn safe_data_image(raw: &str) -> Option<&str> {
    let v = raw.trim();
    if v.len() > 2 * 1024 * 1024 || v.contains(['"', '\'', '(', ')', '<', '>', '\r', '\n']) {
        return None;
    }
    let lower = v.get(..40).unwrap_or(v).to_ascii_lowercase();
    let ok = [
        "data:image/png;base64,",
        "data:image/jpeg;base64,",
        "data:image/jpg;base64,",
        "data:image/gif;base64,",
        "data:image/webp;base64,",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix));
    ok.then_some(v)
}

fn resolve_cid(cid_raw: &str, opts: &RenderOptions<'_>) -> Option<String> {
    let cid = cid_raw.trim().trim_matches(['<', '>']);
    if cid.is_empty() {
        return None;
    }
    if opts.shadow && opts.msg_id > 0 {
        let known = opts
            .cid_known
            .map_or_else(|| opts.cid_data.contains_key(cid), |s| s.contains(cid));
        if known {
            return Some(format!(
                "mailgull-cid://msg/{}/{}",
                opts.msg_id,
                percent_encode(cid)
            ));
        }
        return None;
    }
    opts.cid_data.get(cid).cloned()
}

fn remote_proxy_url(url: &str, opts: &RenderOptions<'_>) -> String {
    format!(
        "mailgull-remote://img?u={}&t={}",
        percent_encode(url),
        percent_encode(opts.remote_token)
    )
}

fn rewrite_css_urls(
    value: &str,
    opts: &RenderOptions<'_>,
    stats: &mut RenderedHtml,
) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    if lower.contains("image-set(")
        || lower.contains("expression(")
        || lower.contains("javascript:")
        || lower.contains("vbscript:")
        || lower.contains("</style")
        || value.contains('\\')
    {
        return None;
    }
    if !lower.contains("url(") {
        return Some(value.to_owned());
    }
    let mut out = String::with_capacity(value.len());
    let mut i = 0;
    let bytes = value.as_bytes();
    while i < bytes.len() {
        let rem_lower = &lower[i..];
        let Some(pos) = rem_lower.find("url(") else {
            out.push_str(&value[i..]);
            break;
        };
        out.push_str(&value[i..i + pos]);
        let arg_start = i + pos + 4;
        let rel_end = value[arg_start..].find(')')?;
        let raw_arg = value[arg_start..arg_start + rel_end]
            .trim()
            .trim_matches(['"', '\''])
            .trim();
        if let Some(cid) = raw_arg.strip_prefix("cid:") {
            if let Some(resolved) = resolve_cid(cid, opts) {
                out.push_str(&format!("url(\"{resolved}\")"));
            }
        } else if let Some(data_uri) = safe_data_image(raw_arg) {
            out.push_str(&format!("url(\"{data_uri}\")"));
        } else if let Some(remote) = safe_remote_url(raw_arg) {
            stats.has_remote_images = true;
            if opts.allow_remote_images {
                out.push_str(&format!("url(\"{}\")", remote_proxy_url(&remote, opts)));
            } else {
                stats.blocked_remote_images += 1;
            }
        }
        i = arg_start + rel_end + 1;
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn split_css_decls(input: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    let mut quote = None;
    for (i, ch) in input.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ';' if depth == 0 => {
                parts.push(&input[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < input.len() {
        parts.push(&input[start..]);
    }
    parts
}

fn sanitize_css_decls(raw: &str, opts: &RenderOptions<'_>, stats: &mut RenderedHtml) -> String {
    let clean = strip_css_comments(raw);
    let mut out = String::new();
    for decl in split_css_decls(&clean) {
        let Some((name_raw, val_raw)) = decl.split_once(':') else {
            continue;
        };
        let name = name_raw.trim().to_ascii_lowercase();
        if name.is_empty()
            || name.len() > 64
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            || matches!(
                name.as_str(),
                "behavior" | "-moz-binding" | "z-index" | "content"
            )
        {
            continue;
        }
        let val = val_raw.trim();
        if val.is_empty() || val.len() > 4096 {
            continue;
        }
        if name == "position" {
            let v = val.to_ascii_lowercase();
            let base = v.split_whitespace().next().unwrap_or("");
            if matches!(base, "fixed" | "sticky") {
                out.push_str("position:static;");
                continue;
            }
        }
        let Some(safe_val) = rewrite_css_urls(val, opts, stats) else {
            continue;
        };
        if (name == "background-image" || name == "list-style-image")
            && !safe_val.to_ascii_lowercase().contains("gradient(")
            && !safe_val.to_ascii_lowercase().contains("url(")
            && !safe_val.eq_ignore_ascii_case("none")
        {
            continue;
        }
        out.push_str(&name);
        out.push(':');
        out.push_str(&safe_val);
        out.push(';');
    }
    out
}

fn safe_selector_or_media(raw: &str) -> bool {
    let t = raw.trim();
    if t.is_empty() || t.len() > 512 {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    !t.contains(['\\', '<', '>'])
        && !lower.contains("url(")
        && !lower.contains("javascript:")
        && !lower.contains("expression(")
}

/// Rewrite standalone `html` / `body` type selectors to `.mg-email-body` so
/// email stylesheets work cleanly inside an isolated Shadow Root.
fn scope_shadow_selector(selector: &str) -> String {
    let mut out = String::with_capacity(selector.len() + 16);
    let bytes = selector.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
        let prev_ok = i == 0 || (!is_ident(bytes[i - 1]) && !matches!(bytes[i - 1], b'.' | b'#'));
        if prev_ok {
            let rem = &selector[i..];
            let matched = ["html", "body"].into_iter().find(|kw| {
                rem.len() >= kw.len()
                    && rem[..kw.len()].eq_ignore_ascii_case(kw)
                    && (rem.len() == kw.len() || !is_ident(rem.as_bytes()[kw.len()]))
            });
            if let Some(kw) = matched {
                out.push_str(".mg-email-body");
                i += kw.len();
                continue;
            }
        }
        let ch = selector[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn find_matching_brace(s: &str, open_idx: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote = None;
    for (offset, ch) in s[open_idx..].char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(open_idx + offset);
                }
            }
            _ => {}
        }
    }
    None
}

fn sanitize_stylesheet_inner(
    css: &str,
    opts: &RenderOptions<'_>,
    stats: &mut RenderedHtml,
    depth: usize,
) -> String {
    if depth > 2 || css.len() > 256 * 1024 {
        return String::new();
    }
    let mut out = String::new();
    let mut rest = css;
    while !rest.is_empty() {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let next_semi = rest.find(';');
        let next_brace = rest.find('{');
        if rest.starts_with('@') {
            if let Some(semi) = next_semi
                && next_brace.is_none_or(|b| semi < b)
            {
                rest = &rest[semi + 1..];
                continue;
            }
            let Some(brace) = next_brace else {
                break;
            };
            let Some(close) = find_matching_brace(rest, brace) else {
                break;
            };
            let prelude = rest[..brace].trim();
            let inner = &rest[brace + 1..close];
            rest = &rest[close + 1..];
            let lower = prelude.to_ascii_lowercase();
            if lower.starts_with("@media") && safe_selector_or_media(prelude) {
                let body = sanitize_stylesheet_inner(inner, opts, stats, depth + 1);
                if !body.is_empty() {
                    out.push_str(prelude);
                    out.push('{');
                    out.push_str(&body);
                    out.push('}');
                }
            }
            continue;
        }
        let Some(brace) = next_brace else {
            break;
        };
        let Some(close) = find_matching_brace(rest, brace) else {
            break;
        };
        let selector = rest[..brace].trim();
        let decls = &rest[brace + 1..close];
        rest = &rest[close + 1..];
        if !safe_selector_or_media(selector) {
            continue;
        }
        let clean = sanitize_css_decls(decls, opts, stats);
        if !clean.is_empty() {
            if opts.shadow {
                out.push_str(&scope_shadow_selector(selector));
            } else {
                out.push_str(selector);
            }
            out.push('{');
            out.push_str(&clean);
            out.push('}');
        }
    }
    out
}

fn sanitize_stylesheet(raw: &str, opts: &RenderOptions<'_>, stats: &mut RenderedHtml) -> String {
    let no_comments = strip_css_comments(raw);
    sanitize_stylesheet_inner(&no_comments, opts, stats, 0)
        .replace("</style", "")
        .replace("</STYLE", "")
}

fn safe_ident_list(raw: &str) -> Option<String> {
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '-' | ' '))
        .take(256)
        .collect();
    let trimmed = clean.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn safe_dimension(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.eq_ignore_ascii_case("auto") {
        return Some("auto".into());
    }
    let num = t
        .strip_suffix("px")
        .or_else(|| t.strip_suffix("em"))
        .or_else(|| t.strip_suffix("rem"))
        .or_else(|| t.strip_suffix('%'))
        .unwrap_or(t);
    let parsed: f32 = num.parse().ok()?;
    (parsed.is_finite() && (0.0..=10000.0).contains(&parsed)).then(|| t.to_owned())
}

fn safe_color(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() || t.len() > 48 {
        return None;
    }
    if let Some(hex) = t.strip_prefix('#') {
        return (matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| t.to_owned());
    }
    let lower = t.to_ascii_lowercase();
    if (lower.starts_with("rgb(") || lower.starts_with("rgba("))
        && lower.ends_with(')')
        && lower.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'(' | b')' | b',' | b'.' | b'%' | b' ')
        })
    {
        return Some(t.to_owned());
    }
    t.bytes()
        .all(|b| b.is_ascii_alphabetic())
        .then(|| t.to_owned())
}

fn is_tracking_pixel(node: &Node) -> bool {
    let small = |raw: &str| {
        raw.trim()
            .strip_suffix("px")
            .unwrap_or(raw.trim())
            .parse::<f32>()
            .ok()
            .is_some_and(|v| v > 0.0 && v <= 3.0)
    };
    if small(node.attr("width")) || small(node.attr("height")) {
        return true;
    }
    for decl in node.attr("style").split(';') {
        if let Some((k, v)) = decl.split_once(':') {
            let k = k.trim();
            if (k.eq_ignore_ascii_case("width") || k.eq_ignore_ascii_case("height")) && small(v) {
                return true;
            }
        }
    }
    false
}

fn push_common_attrs(
    out: &mut String,
    tag: &str,
    node: &Node,
    opts: &RenderOptions<'_>,
    stats: &mut RenderedHtml,
) {
    if let Some(v) = safe_ident_list(node.attr("class")) {
        out.push_str(&format!(" class=\"{}\"", escape(&v)));
    }
    if let Some(v) = safe_ident_list(node.attr("id")) {
        out.push_str(&format!(" id=\"{}\"", escape(&v)));
    }
    let style = node.attr("style");
    if !style.is_empty() {
        let clean = sanitize_css_decls(style, opts, stats);
        if !clean.is_empty() {
            out.push_str(&format!(" style=\"{}\"", escape(&clean)));
        }
    }
    let align = node.attr("align").trim().to_ascii_lowercase();
    if matches!(align.as_str(), "left" | "center" | "right" | "justify") {
        out.push_str(&format!(" align=\"{align}\""));
    }
    let valign = node.attr("valign").trim().to_ascii_lowercase();
    if matches!(valign.as_str(), "top" | "middle" | "bottom" | "baseline") {
        out.push_str(&format!(" valign=\"{valign}\""));
    }
    let dir = node.attr("dir").trim().to_ascii_lowercase();
    if matches!(dir.as_str(), "ltr" | "rtl" | "auto") {
        out.push_str(&format!(" dir=\"{dir}\""));
    }
    let role = node.attr("role").trim().to_ascii_lowercase();
    if matches!(
        role.as_str(),
        "presentation" | "none" | "table" | "row" | "cell" | "img" | "list" | "listitem" | "region"
    ) {
        out.push_str(&format!(" role=\"{role}\""));
    }
    for attr in ["width", "height"] {
        if let Some(v) = safe_dimension(node.attr(attr)) {
            out.push_str(&format!(" {attr}=\"{}\"", escape(&v)));
        }
    }
    if let Some(v) = safe_color(node.attr("bgcolor")) {
        out.push_str(&format!(" bgcolor=\"{}\"", escape(&v)));
    }
    if tag == "font" {
        if let Some(v) = safe_color(node.attr("color")) {
            out.push_str(&format!(" color=\"{}\"", escape(&v)));
        }
        let face: String = node
            .attr("face")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, ',' | ' ' | '-' | '_'))
            .take(128)
            .collect();
        if !face.trim().is_empty() {
            out.push_str(&format!(" face=\"{}\"", escape(face.trim())));
        }
        let size = node.attr("size").trim();
        if size.parse::<i8>().is_ok_and(|n| (-4..=7).contains(&n)) {
            out.push_str(&format!(" size=\"{size}\""));
        }
    }
    if matches!(tag, "table" | "td" | "th" | "img") {
        for attr in ["border", "cellpadding", "cellspacing"] {
            if let Ok(n) = node.attr(attr).trim().parse::<u8>()
                && n <= 64
            {
                out.push_str(&format!(" {attr}=\"{n}\""));
            }
        }
    }
    if matches!(tag, "td" | "th") {
        for a in ["colspan", "rowspan"] {
            if let Ok(n) = node.attr(a).trim().parse::<u8>()
                && (1..=16).contains(&n)
            {
                out.push_str(&format!(" {a}=\"{n}\""));
            }
        }
    }
    if tag == "details" && node.has("open") {
        out.push_str(" open");
    }
}

fn sanitize_document(
    src: &str,
    opts: &RenderOptions<'_>,
) -> (RenderedHtml, String, String, String, bool, bool) {
    let mut stats = RenderedHtml::default();
    let mut styles = String::new();
    let mut body = String::new();
    let mut body_attrs = String::new();
    let mut skip = 0usize;
    let mut in_head = 0usize;
    let mut in_style = false;
    let mut style_buf = String::new();
    let mut dark_aware = false;
    let mut rich_visual = false;

    for node in parse(src) {
        let tag = node.tag.as_str();
        if tag == "meta" && !node.end {
            if node.attr("name").eq_ignore_ascii_case("color-scheme")
                && node.attr("content").to_ascii_lowercase().contains("dark")
            {
                dark_aware = true;
            }
            continue;
        }
        if tag == "html" && !node.end {
            if node
                .attr("style")
                .to_ascii_lowercase()
                .contains("color-scheme")
                && node.attr("style").to_ascii_lowercase().contains("dark")
            {
                dark_aware = true;
            }
            continue;
        }
        if tag == "style" {
            if skip == 0 {
                if node.end {
                    if in_style {
                        if style_buf
                            .to_ascii_lowercase()
                            .contains("prefers-color-scheme:dark")
                            || style_buf
                                .to_ascii_lowercase()
                                .contains("prefers-color-scheme: dark")
                        {
                            dark_aware = true;
                        }
                        let clean = sanitize_stylesheet(&style_buf, opts, &mut stats);
                        if !clean.is_empty() {
                            styles.push_str(&clean);
                            styles.push('\n');
                        }
                        style_buf.clear();
                        in_style = false;
                    }
                } else {
                    in_style = true;
                    style_buf.clear();
                }
            }
            continue;
        }
        if in_style {
            if tag.is_empty() {
                style_buf.push_str(&node.text);
            }
            continue;
        }
        if is_dropped_subtree(tag) {
            if node.end {
                skip = skip.saturating_sub(1);
            } else {
                skip += 1;
            }
            continue;
        }
        if skip > 0 {
            continue;
        }
        if tag == "head" {
            if node.end {
                in_head = in_head.saturating_sub(1);
            } else {
                in_head += 1;
            }
            continue;
        }
        if in_head > 0 {
            continue;
        }
        if tag == "body" {
            if !node.end && body_attrs.is_empty() {
                if !node.attr("bgcolor").is_empty() || !node.attr("style").is_empty() {
                    rich_visual = true;
                }
                push_common_attrs(&mut body_attrs, "body", &node, opts, &mut stats);
            }
            continue;
        }
        if tag.is_empty() {
            body.push_str(&escape(&node.text));
            continue;
        }
        if !node.end
            && (tag == "table"
                || !node.attr("bgcolor").is_empty()
                || node
                    .attr("style")
                    .to_ascii_lowercase()
                    .contains("background"))
        {
            rich_visual = true;
        }
        if tag == "img" && !node.end {
            let alt = escape(node.attr("alt"));
            let src_attr = node.attr("src").trim();
            let resolved = if let Some(cid) = src_attr.strip_prefix("cid:") {
                resolve_cid(cid, opts)
            } else if let Some(data_uri) = safe_data_image(src_attr) {
                Some(data_uri.to_owned())
            } else if let Some(remote) = safe_remote_url(src_attr) {
                stats.has_remote_images = true;
                if opts.allow_remote_images {
                    Some(remote_proxy_url(&remote, opts))
                } else {
                    stats.blocked_remote_images += 1;
                    None
                }
            } else {
                None
            };
            if let Some(final_src) = resolved {
                body.push_str(&format!(
                    "<img decoding=\"async\" alt=\"{alt}\" src=\"{}\"",
                    escape(&final_src)
                ));
                push_common_attrs(&mut body, "img", &node, opts, &mut stats);
                body.push('>');
            } else if !alt.is_empty() && !is_tracking_pixel(&node) {
                if opts.shadow {
                    body.push_str(&format!("<span class=\"mg-alt\">{alt}</span>"));
                } else {
                    body.push_str(&format!("【{alt}】"));
                }
            }
            continue;
        }
        if !is_allowed_tag(tag) {
            continue;
        }
        if node.end {
            if !is_void_tag(tag) {
                body.push_str(&format!("</{tag}>"));
            }
        } else {
            body.push('<');
            body.push_str(tag);
            if tag == "a"
                && let Ok(u) = url::Url::parse(node.attr("href").trim())
                && u.scheme() == "https"
                && u.username().is_empty()
                && u.password().is_none()
            {
                body.push_str(&format!(
                    " href=\"{}\" rel=\"noreferrer noopener\"",
                    escape(u.as_str())
                ));
            }
            push_common_attrs(&mut body, tag, &node, opts, &mut stats);
            body.push('>');
        }
    }

    (stats, styles, body, body_attrs, dark_aware, rich_visual)
}

/// Produce a self-contained HTML+CSS fragment designed to mount directly into
/// an isolated Shadow Root inside the persistent thread WKWebView.
pub fn render_shadow_fragment(src: &str, opts: &RenderOptions<'_>) -> RenderedHtml {
    let mut shadow_opts = opts.clone();
    shadow_opts.shadow = true;
    let (mut stats, styles, body, body_attrs, dark_aware, rich_visual) =
        sanitize_document(src, &shadow_opts);
    let light_paper = opts.dark && rich_visual && !dark_aware;
    let (bg, fg, link, border, quote, alt_bg, radius, pad) = if !opts.dark || light_paper {
        (
            "#ffffff",
            "#242830",
            "#1758bb",
            "#d4dae4",
            "#5a6373",
            "#f1f4f9",
            if light_paper { "10px" } else { "0" },
            if light_paper { "12px" } else { "2px 0 8px 0" },
        )
    } else {
        (
            "transparent",
            "#e8eef5",
            "#7cb2ff",
            "#344150",
            "#9aa9ba",
            "#242d37",
            "0",
            "2px 0 8px 0",
        )
    };
    let mut out = String::with_capacity(body.len() + styles.len() + 640);
    out.push_str(&format!(
        "<style>:host{{display:block;contain:layout style}}\
        .mg-email-body{{background:{bg};color:{fg};border-radius:{radius};padding:{pad};box-sizing:border-box;width:100%;font:14.5px/1.6 -apple-system,BlinkMacSystemFont,'PingFang SC',sans-serif;overflow-wrap:break-word;overflow-x:auto}}\
        img{{max-width:100%;height:auto}}table{{max-width:100%}}\
        blockquote{{margin:8px 0 8px 4px;padding-left:14px;border-left:3px solid {border};color:{quote}}}\
        pre{{white-space:pre-wrap;overflow-x:auto}}a{{color:{link}}}\
        details>summary{{cursor:pointer}}\
        .mg-alt{{display:inline-block;padding:1px 6px;border-radius:4px;background:{alt_bg};color:{quote};font-size:12px}}</style>"
    ));
    if !styles.is_empty() {
        out.push_str("<style>");
        out.push_str(&styles);
        out.push_str("</style>");
    }
    out.push_str("<div class=\"mg-email-body\"");
    out.push_str(&body_attrs);
    out.push('>');
    out.push_str(&body);
    out.push_str("</div>");
    stats.html = out;
    stats
}

pub fn safe_html(src: &str, images: &BTreeMap<String, String>) -> String {
    let opts = RenderOptions {
        msg_id: 0,
        cid_data: images,
        cid_known: None,
        allow_remote_images: false,
        remote_token: "",
        dark: false,
        shadow: false,
    };
    let (_, styles, body, _, _, _) = sanitize_document(src, &opts);
    let mut out = String::with_capacity(body.len() + styles.len() + 512);
    out.push_str(
        "<!doctype html><html><head><meta charset=utf-8><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src mailgull-cid: data:; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'; frame-src 'none'\"><style>body{font:15px/1.6 -apple-system,BlinkMacSystemFont,'PingFang SC',sans-serif;max-width:780px;margin:25px auto;padding:16px;overflow-wrap:anywhere;color:#242830}img,table{max-width:100%;height:auto}blockquote{margin-left:8px;padding-left:16px;border-left:3px solid #d4dae4;color:#5a6373}pre{white-space:pre-wrap}td,th{padding:4px}a{color:#1758bb}</style>",
    );
    if !styles.is_empty() {
        out.push_str("<style>");
        out.push_str(&styles);
        out.push_str("</style>");
    }
    out.push_str("</head><body>");
    out.push_str(&body);
    out.push_str("</body></html>");
    out
}

fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        if let Some((entity, tail)) = after.split_once(';')
            && !entity.is_empty()
            && entity.len() <= 12
        {
            let decoded = match entity {
                "nbsp" => Some(' '),
                "zwnj" | "zwj" | "shy" => Some('\0'),
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "hellip" => Some('…'),
                "copy" => Some('©'),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                if ch != '\0' {
                    out.push(ch);
                }
                rest = tail;
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn strip_noise_chars(input: &str) -> String {
    let mut cleaned = String::with_capacity(input.len());
    let mut rest = input;
    while let Some((before, after)) = rest.split_once("<!--") {
        cleaned.push_str(before);
        match after.split_once("-->") {
            Some((_, tail)) => rest = tail,
            None => {
                rest = "";
                break;
            }
        }
    }
    cleaned.push_str(rest);
    cleaned
        .chars()
        .filter(|c| {
            !matches!(
                *c,
                '\u{200b}'..='\u{200d}' | '\u{feff}' | '\u{034f}' | '\u{00ad}'
            )
        })
        .collect()
}

pub fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut skip = 0usize;
    let mut hidden_depth = 0usize;
    let mut hidden_stack = Vec::new();
    for node in parse(html) {
        let tag = node.tag.as_str();
        if matches!(tag, "head" | "style") || is_dropped_subtree(tag) {
            if node.end {
                skip = skip.saturating_sub(1);
            } else {
                skip += 1;
            }
            continue;
        }
        if skip > 0 {
            continue;
        }
        if tag.is_empty() {
            if hidden_depth == 0 {
                out.push_str(&node.text);
            }
            continue;
        }
        if node.end {
            if hidden_stack.pop().unwrap_or(false) {
                hidden_depth = hidden_depth.saturating_sub(1);
            }
            if hidden_depth == 0
                && matches!(
                    tag,
                    "p" | "div"
                        | "tr"
                        | "li"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "blockquote"
                        | "section"
                )
                && !out.ends_with('\n')
            {
                out.push('\n');
            }
        } else {
            let style = node.attr("style").to_ascii_lowercase().replace(' ', "");
            let hidden = node.has("hidden")
                || style.contains("display:none")
                || style.contains("visibility:hidden")
                || style.contains("max-height:0");
            if !is_void_tag(tag) && tag != "img" {
                hidden_stack.push(hidden);
                if hidden {
                    hidden_depth += 1;
                }
            }
            if hidden_depth == 0 && matches!(tag, "br" | "hr") && !out.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    strip_noise_chars(&decode_entities(&out)).trim().to_owned()
}

pub fn clean_plain(plain: &str, html: &str) -> String {
    let cleaned = strip_noise_chars(&decode_entities(plain));
    let trimmed = cleaned.trim();
    let lower = trimmed.to_ascii_lowercase();
    let stub = trimmed.is_empty()
        || lower.contains("plain text version not available")
        || (trimmed.chars().count() < 80 && html.len() > 2000);
    if stub && !html.is_empty() {
        let fallback = html_to_text(html);
        if !fallback.is_empty() {
            return fallback;
        }
    }
    cleaned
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
    fn shadow_css_fidelity_and_privacy_isolation() {
        let html = r##"<html><head>
            <style>
                @import url("https://evil.test/a.css");
                @font-face { font-family: X; src: url("https://evil.test/f.woff2"); }
                body { background-color: #f4f4f4; position: fixed; z-index: 9999; }
                tbody td { color: #222; }
                @media (max-width: 600px) { .card { width: 100%; background: url(https://cdn.example/bg.png) #fff; } }
            </style>
        </head><body bgcolor="#fafafa">
            <table width="600" cellpadding="8" class="card"><tr>
                <td style="padding:12px;color:#111"><details open><summary>详情</summary>
                    <img src="cid:hero" width="300" alt="头图">
                    <img src="https://cdn.example/banner.png" width="600" height="200" alt="横幅">
                    <img src="https://cdn.example/px.gif" width="1" height="1" alt="像素">
                </details></td>
            </tr></table>
        </body></html>"##;
        let known = BTreeSet::from(["hero".to_owned()]);
        let empty = BTreeMap::new();
        let blocked = render_shadow_fragment(
            html,
            &RenderOptions {
                msg_id: 42,
                cid_data: &empty,
                cid_known: Some(&known),
                allow_remote_images: false,
                remote_token: "tok1",
                dark: false,
                shadow: true,
            },
        );
        assert!(blocked.has_remote_images && blocked.blocked_remote_images == 3);
        assert!(
            blocked
                .html
                .contains(".mg-email-body{background-color:#f4f4f4;position:static;}")
        );
        assert!(blocked.html.contains("tbody td{color:#222;}"));
        assert!(blocked.html.contains("@media (max-width: 600px)"));
        assert!(blocked.html.contains("mailgull-cid://msg/42/hero"));
        assert!(blocked.html.contains("<details open>"));
        assert!(!blocked.html.contains("evil.test"));
        assert!(!blocked.html.contains("cdn.example"));
        assert!(!blocked.html.contains("像素"));
        assert!(blocked.html.contains("横幅"));

        let allowed = render_shadow_fragment(
            html,
            &RenderOptions {
                msg_id: 42,
                cid_data: &empty,
                cid_known: Some(&known),
                allow_remote_images: true,
                remote_token: "tok1",
                dark: true,
                shadow: true,
            },
        );
        assert_eq!(allowed.blocked_remote_images, 0);
        assert!(
            allowed.html.contains(
                "mailgull-remote://img?u=https%3A%2F%2Fcdn.example%2Fbanner.png&amp;t=tok1"
            )
        );
        assert!(allowed.html.contains("width=\"600\" height=\"200\""));
        assert!(allowed.html.contains("decoding=\"async\""));
        assert!(allowed.html.contains("border-radius:10px"));
    }
    #[test]
    fn clean_plain_decodes_entities_and_falls_back_from_stub() {
        assert_eq!(
            clean_plain("Harry&nbsp;&zwnj;&nbsp;&zwnj;<!-- ccr --> Potter", "").trim(),
            "Harry   Potter"
        );
        let rich = format!(
            "<html><body><div style='display:none'>隐藏预标题</div><h1>重要通知</h1><p>正文内容</p>{}</body></html>",
            " ".repeat(2100)
        );
        let text = clean_plain("Plain text version not available", &rich);
        assert!(
            text.contains("重要通知") && text.contains("正文内容") && !text.contains("隐藏预标题")
        );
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
