//! Non-overlapping UTF-8 byte ranges shared by the GPUI editor and the
//! outgoing HTML alternative. The plain-text alternative is always literal.
use crate::markup::escape;
use serde::{Deserialize, Serialize};
use std::ops::Range;

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const UNDERLINE: u8 = 4;
pub const STRIKE: u8 = 8;
pub fn style(mark: &str) -> u8 {
    match mark {
        "**" => BOLD,
        "*" => ITALIC,
        "__" => UNDERLINE,
        "~~" => STRIKE,
        _ => 0,
    }
}
#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StyleSpan {
    pub range: Range<usize>,
    pub attributes: u8,
}
#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Styles(pub Vec<StyleSpan>);
impl Styles {
    pub fn valid(&self, text: &str) -> bool {
        let mut pos = 0;
        self.0.iter().all(|s| {
            let ok = s.range.start >= pos
                && s.range.end <= text.len()
                && !s.range.is_empty()
                && text.is_char_boundary(s.range.start)
                && text.is_char_boundary(s.range.end);
            pos = s.range.end;
            ok
        })
    }
    pub fn at(&self, pos: usize) -> u8 {
        let i = self.0.partition_point(|s| s.range.end <= pos);
        self.0
            .get(i)
            .filter(|s| s.range.contains(&pos))
            .map_or(0, |s| s.attributes)
    }
    fn push(&mut self, range: Range<usize>, bits: u8) {
        if range.is_empty() || bits == 0 {
            return;
        }
        if let Some(prev) = self.0.last_mut()
            && prev.attributes == bits
            && prev.range.end == range.start
        {
            prev.range.end = range.end;
            return;
        }
        self.0.push(StyleSpan {
            range,
            attributes: bits,
        });
    }
    pub fn replace(&mut self, old: Range<usize>, length: usize, attributes: u8) {
        if self.0.is_empty() && attributes == 0 {
            return;
        }
        let mut out = Self::default();
        for s in &self.0 {
            if s.range.start >= old.start {
                break;
            }
            out.push(s.range.start..s.range.end.min(old.start), s.attributes);
        }
        let finish = old.start + length;
        out.push(old.start..finish, attributes);
        for s in &self.0 {
            if s.range.end <= old.end {
                continue;
            }
            let begin = finish + s.range.start.saturating_sub(old.end);
            let end = finish + (s.range.end - old.end);
            out.push(begin..end, s.attributes);
        }
        *self = out;
    }
    pub fn runs(&self, len: usize) -> Vec<StyleSpan> {
        let mut out = Vec::new();
        let mut pos = 0;
        for s in &self.0 {
            if s.range.start > pos {
                out.push(StyleSpan {
                    range: pos..s.range.start,
                    attributes: 0,
                });
            }
            out.push(s.clone());
            pos = s.range.end;
        }
        if pos < len {
            out.push(StyleSpan {
                range: pos..len,
                attributes: 0,
            });
        }
        out
    }
    pub fn toggle(&mut self, selected: Range<usize>, bits: u8, len: usize) {
        if selected.is_empty() {
            return;
        }
        let runs = self.runs(len);
        let remove = runs
            .iter()
            .filter(|s| s.range.end > selected.start && s.range.start < selected.end)
            .all(|s| s.attributes & bits == bits);
        let mut updated = Self::default();
        for s in runs {
            let start = s.range.start.max(selected.start);
            let end = s.range.end.min(selected.end);
            if start >= end {
                updated.push(s.range, s.attributes);
                continue;
            }
            updated.push(s.range.start..start, s.attributes);
            updated.push(
                start..end,
                if remove {
                    s.attributes & !bits
                } else {
                    s.attributes | bits
                },
            );
            updated.push(end..s.range.end, s.attributes);
        }
        *self = updated;
    }
    /// Recover the supported inline formatting from a MIME alternative.
    /// Keep the plain text authoritative. Unrelated alternatives must never
    /// introduce hidden text, links, or attributes into an outgoing draft.
    pub fn from_alternative(plain: &str, html: &str) -> Self {
        let mut result = Self::default();
        if html.is_empty() || plain.is_empty() {
            return result;
        }
        let mut chars = plain.char_indices().filter(|(_, ch)| !ch.is_whitespace());
        let mut stack = Vec::new();
        let (mut hidden, mut style) = (false, 0u8);
        for node in crate::markup::parse(html) {
            if node.end {
                (hidden, style) = stack.pop().unwrap_or_default();
            } else if node.tag.is_empty() {
                if hidden {
                    continue;
                }
                for ch in node.text.chars().filter(|c| !c.is_whitespace()) {
                    let Some((pos, source)) = chars.next() else {
                        return Self::default();
                    };
                    if ch != source {
                        return Self::default();
                    }
                    if style != 0 {
                        let start = result
                            .0
                            .last()
                            .filter(|s| {
                                s.attributes == style && plain[s.range.end..pos].trim().is_empty()
                            })
                            .map_or(pos, |s| s.range.end);
                        result.push(start..pos + source.len_utf8(), style);
                    }
                }
            } else {
                stack.push((hidden, style));
                match node.tag.as_str() {
                    "script" | "style" | "head" | "iframe" | "object" | "svg" | "math"
                    | "template" | "noscript" | "form" => hidden = true,
                    "strong" | "b" => style |= BOLD,
                    "i" | "em" => style |= ITALIC,
                    "u" => style |= UNDERLINE,
                    "s" | "strike" | "del" => style |= STRIKE,
                    _ => {}
                }
                for declaration in node.attr("style").split(';') {
                    let Some((name, value)) = declaration.split_once(':') else {
                        continue;
                    };
                    match (
                        name.trim().to_ascii_lowercase().as_str(),
                        value.trim().to_ascii_lowercase().as_str(),
                    ) {
                        ("font-weight", "bold" | "bolder" | "600" | "700" | "800" | "900") => {
                            style |= BOLD
                        }
                        ("font-style", "italic" | "oblique") => style |= ITALIC,
                        ("text-decoration" | "text-decoration-line", v) => {
                            for part in v.split_whitespace() {
                                match part {
                                    "underline" => style |= UNDERLINE,
                                    "line-through" => style |= STRIKE,
                                    _ => {}
                                }
                            }
                        }
                        ("display", "none") | ("visibility", "hidden") => hidden = true,
                        _ => {}
                    }
                }
            }
        }
        if chars.next().is_some() || !result.valid(plain) {
            return Self::default();
        }
        result
    }

    pub fn html(&self, text: &str) -> String {
        if !self.valid(text) {
            return format!("<pre>{}</pre>", escape(text));
        }
        let tags = [
            (BOLD, "strong"),
            (ITALIC, "em"),
            (UNDERLINE, "u"),
            (STRIKE, "s"),
        ];
        let mut html = String::from(
            "<div style=\"font:15px/1.55 system-ui,sans-serif;white-space:pre-wrap\">",
        );
        for run in self.runs(text.len()) {
            for (k, tag) in tags {
                if run.attributes & k != 0 {
                    html.push_str(&format!("<{tag}>"));
                }
            }
            html.push_str(&escape(&text[run.range]).replace('\n', "<br>"));
            for (k, tag) in tags.into_iter().rev() {
                if run.attributes & k != 0 {
                    html.push_str(&format!("</{tag}>"));
                }
            }
        }
        html.push_str("</div>");
        html
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn returning_to_an_html_draft_only_recovers_matching_visible_styles() {
        let body = "你好 📮\n交付日期！";
        let html = r#"<head><title>head</title></head><script>ignored()</script>
            <div><b>你好 <em>📮</em></b><br>
            <span style="font-weight:700;text-decoration: underline line-through">交付日期</span>！</div>"#;
        let s = Styles::from_alternative(body, html);
        assert!(s.valid(body));
        assert_eq!(s.at(0), BOLD);
        assert_eq!(s.at("你好 ".len()), BOLD | ITALIC);
        assert_eq!(s.at("你好 📮\n".len()), BOLD | UNDERLINE | STRIKE);
        assert_eq!(s.at(body.len() - 1), 0);
        assert_eq!(Styles::from_alternative(body, &s.html(body)), s);
        for html in [
            r#"<b>正文已变更</b>"#,
            r#"<b>你好 📮</b>"#,
            r#"<div hidden><b>别的内容</b></div><span>你好 📮交付日期！</span>"#,
        ] {
            assert!(Styles::from_alternative(body, html).0.is_empty());
        }
    }
    #[test]
    fn ranges_survive_unicode_edits_and_nested_styles() {
        let mut s = Styles::default();
        let mut t = "hi邮件🌐!!".to_owned();
        s.toggle(2..12, BOLD, t.len());
        s.toggle(8..14, ITALIC, t.len());
        assert_eq!(s.html(&t).matches("<strong>").count(), 2);
        assert!(s.html(&t).contains("<strong><em>🌐</em></strong>"));
        t.replace_range(2..8, "A");
        s.replace(2..8, 1, BOLD);
        assert!(s.valid(&t));
        assert_eq!(s.at(2), BOLD);
        assert_eq!(s.at(3), BOLD | ITALIC);
        s.toggle(2..7, BOLD, t.len());
        assert_eq!(s.at(3), ITALIC);
        t.insert_str(3, "<x>");
        s.replace(3..3, 3, ITALIC);
        assert!(s.html(&t).contains("&lt;x&gt;"));
        assert!(!s.html(&t).contains("<x>"));
        s.replace(0..t.len(), 0, 0);
        assert!(s.0.is_empty());
    }
}
