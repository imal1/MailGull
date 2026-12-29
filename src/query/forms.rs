//! Preserve Gmail expressions when opening the form or toggling filters.
//! Only independent terms at the top-level conjunction may be extracted.
use super::{Expr, Parser, Token, lex, parse};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;

fn clauses(input: &str) -> Result<Vec<(&str, Expr)>> {
    let mut starts = Vec::new();
    let mut p = Parser {
        tokens: lex(input, Some(&mut starts))?,
        pos: 0,
    };
    starts.push(input.len());
    let mut clauses = Vec::new();
    while p.peek().is_some() {
        let start = starts[p.pos];
        let expr = p.term("", 0)?;
        clauses.push((input[start..starts[p.pos]].trim(), expr));
        match p.peek() {
            Some(Token::Or) => return Ok(vec![(input.trim(), parse(input)?)]),
            Some(Token::And) => {
                p.pos += 1;
                ensure!(p.peek().is_some(), "AND 后缺少搜索条件");
            }
            _ => {}
        }
    }
    Ok(clauses)
}

/// Display only independently removable conditions. Keep phrases, groups and
/// alternatives intact, including while an unfinished query is being typed.
pub fn display_clauses(input: &str) -> Vec<&str> {
    clauses(input).map_or_else(
        |_| vec![input],
        |items| items.into_iter().map(|(raw, _)| raw).collect(),
    )
}

pub fn active_filters(input: &str) -> Vec<String> {
    clauses(input)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, expr)| match expr {
            Expr::Term(k, v) if !k.is_empty() => Some(format!("{k}:{}", v.to_ascii_lowercase())),
            _ => None,
        })
        .collect()
}

fn combine(base: &str, filter: &str) -> String {
    if filter.is_empty() {
        return base.trim().to_owned();
    }
    if base.trim().is_empty() {
        return filter.to_owned();
    }
    if matches!(parse(base), Ok(Expr::Or(_))) {
        format!("({base}) {filter}")
    } else {
        format!("{base} {filter}")
    }
}

pub fn toggle(input: &str, filter: &str) -> Result<String> {
    let clauses = clauses(input)?;
    let mut kept = Vec::new();
    for (raw, expr) in &clauses {
        if let Expr::Term(k, v) = expr
            && !k.is_empty()
            && format!("{k}:{v}").eq_ignore_ascii_case(filter)
        {
            continue;
        }
        kept.push(*raw);
    }
    Ok(if kept.len() < clauses.len() {
        kept.join(" ")
    } else {
        combine(input, filter)
    })
}

pub const FIELDS: [&str; 9] = [
    "from",
    "recipient",
    "title",
    "contains",
    "exclude",
    "file",
    "after",
    "before",
    "size",
];

#[derive(Default)]
pub struct Form {
    pub fields: BTreeMap<&'static str, String>,
    pub attachment: bool,
    pub anywhere: bool,
    pub smaller: bool,
}

fn literal(value: &str) -> String {
    if value
        .chars()
        .any(|c| c.is_whitespace() || "(){}\":".contains(c))
        || value.starts_with('-')
        || matches!(value, "AND" | "OR" | "AROUND" | "或")
    {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        value.into()
    }
}
impl Form {
    pub fn read(input: &str) -> Self {
        let mut form = Self::default();
        let Ok(clauses) = clauses(input) else {
            form.fields.insert("contains", input.into());
            return form;
        };
        let mut rest = Vec::new();
        for (raw, expr) in clauses {
            let (name, value) = match expr {
                Expr::Term(k, v) => match k.as_str() {
                    "has" if v.eq_ignore_ascii_case("attachment") => {
                        form.attachment = true;
                        continue;
                    }
                    "in" if v.eq_ignore_ascii_case("anywhere") => {
                        form.anywhere = true;
                        continue;
                    }
                    "from" => ("from", v),
                    "to" => ("recipient", v),
                    "subject" => ("title", v),
                    "filename" => ("file", v),
                    "after" => ("after", v),
                    "before" => ("before", v),
                    "size" | "larger" | "smaller" if !form.fields.contains_key("size") => {
                        form.smaller = k == "smaller";
                        ("size", v)
                    }
                    _ => {
                        rest.push(raw);
                        continue;
                    }
                },
                Expr::Not(inner) => match *inner {
                    Expr::Term(k, v) if k.is_empty() => ("exclude", v),
                    _ => {
                        rest.push(raw);
                        continue;
                    }
                },
                _ => {
                    rest.push(raw);
                    continue;
                }
            };
            if let std::collections::btree_map::Entry::Vacant(entry) = form.fields.entry(name) {
                entry.insert(value);
            } else {
                rest.push(raw);
            }
        }
        form.fields.insert("contains", rest.join(" "));
        form
    }
    pub fn query(&self) -> String {
        let mut filters = Vec::new();
        for (input, key) in [
            ("from", "from:"),
            ("recipient", "to:"),
            ("title", "subject:"),
            ("exclude", "-"),
            ("file", "filename:"),
            ("after", "after:"),
            ("before", "before:"),
            ("size", if self.smaller { "smaller:" } else { "larger:" }),
        ] {
            if let Some(val) = self
                .fields
                .get(input)
                .map(|v| v.trim())
                .filter(|v| !v.is_empty())
            {
                filters.push(format!("{key}{}", literal(val)));
            }
        }
        if self.attachment {
            filters.push("has:attachment".into());
        }
        if self.anywhere {
            filters.push("in:anywhere".into());
        }
        let base = self.fields.get("contains").map_or("", |s| s.trim());
        combine(base, &filters.join(" "))
    }
}
