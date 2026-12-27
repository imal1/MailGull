use anyhow::{Result, bail, ensure};
use chrono::{DateTime, Days, Local, Months, NaiveDate, TimeZone};

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    All,
    Term(String, String),
    Not(Box<Self>),
    And(Vec<Self>),
    Or(Vec<Self>),
    Near {
        field: String,
        left: String,
        right: String,
        distance: usize,
        ordered: bool,
    },
}
impl Expr {
    pub fn include_hidden(&self) -> bool {
        match self {
            Self::Term(k, v) => {
                matches!(k.as_str(), "in" | "label" | "is")
                    && matches!(
                        v.to_ascii_lowercase().as_str(),
                        "anywhere" | "spam" | "trash" | "bin"
                    )
            }
            Self::And(items) | Self::Or(items) => items.iter().any(Self::include_hidden),
            _ => false,
        }
    }
    pub fn conversation_text(&self) -> bool {
        match self {
            Self::Term(k, _) => matches!(
                k.as_str(),
                "" | "from"
                    | "to"
                    | "cc"
                    | "bcc"
                    | "subject"
                    | "body"
                    | "filename"
                    | "deliveredto"
                    | "list"
            ),
            Self::Near { .. } => true,
            Self::Or(items) | Self::And(items) => items.iter().all(Self::conversation_text),
            _ => false,
        }
    }
    pub(crate) fn title_terms<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Self::Term(k, v) if k.is_empty() || k == "subject" => out.push(v),
            Self::And(items) | Self::Or(items) => {
                for e in items {
                    e.title_terms(out)
                }
            }
            Self::Near {
                field, left, right, ..
            } if field.is_empty() || field == "subject" => {
                out.push(left);
                out.push(right);
            }
            _ => {}
        }
    }
    pub fn highlights(&self, out: &mut Vec<String>) {
        match self {
            Self::Term(k, v)
                if matches!(
                    k.as_str(),
                    "" | "from" | "to" | "subject" | "filename" | "cc" | "bcc" | "body"
                ) =>
            {
                out.push(v.clone())
            }
            Self::And(items) | Self::Or(items) => {
                for e in items {
                    e.highlights(out)
                }
            }
            Self::Near { left, right, .. } => {
                out.push(left.clone());
                out.push(right.clone());
            }
            _ => {}
        }
    }
}
#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String, bool, bool),
    Open(char),
    Close(char),
    Not,
    And,
    Or,
    Around,
}
pub mod forms;

fn lex(input: &str, mut starts: Option<&mut Vec<usize>>) -> Result<Vec<Token>> {
    ensure!(input.len() <= 8192, "搜索内容太长");
    let mut stream = input.char_indices().peekable();
    let mut tokens = Vec::new();
    while let Some((offset, c)) = stream.next() {
        if c.is_whitespace() {
            continue;
        }
        ensure!(tokens.len() < 256, "搜索条件过多");
        if let Some(offsets) = &mut starts {
            offsets.push(offset);
        }
        tokens.push(match c {
            '(' | '{' => Token::Open(c),
            ')' | '}' => Token::Close(c),
            '-' => Token::Not,
            _ => {
                let mut buf = String::new();
                let mut quoted = c == '"';
                let mut literal = quoted;
                if !quoted {
                    buf.push(c);
                }
                while let Some((_, next)) = stream.peek().copied() {
                    if !quoted && (next.is_whitespace() || "(){}".contains(next)) {
                        break;
                    }
                    stream.next();
                    match next {
                        '\\' if quoted => {
                            if let Some((_, ch)) = stream.next() {
                                buf.push(ch)
                            }
                        }
                        '"' => {
                            literal = true;
                            quoted = !quoted;
                        }
                        _ => buf.push(next),
                    }
                }
                ensure!(!quoted, "还缺少右引号");
                match buf.as_str() {
                    "OR" | "或" if !literal => Token::Or,
                    "AND" if !literal => Token::And,
                    "AROUND" if !literal => Token::Around,
                    _ => Token::Word(buf, literal, c == '"'),
                }
            }
        });
    }
    Ok(tokens)
}

pub fn parse(input: &str) -> Result<Expr> {
    let mut p = Parser {
        tokens: lex(input, None)?,
        pos: 0,
    };
    if p.tokens.is_empty() {
        return Ok(Expr::All);
    }
    let expr = p.or("", 0)?;
    ensure!(p.pos == p.tokens.len(), "请检查括号和逻辑表达式");
    Ok(expr)
}
struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}
impl Parser {
    fn take(&mut self) -> Result<Token> {
        let val = self
            .tokens
            .get(self.pos)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("缺少搜索条件"))?;
        self.pos += 1;
        Ok(val)
    }
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }
    fn or(&mut self, field: &str, depth: usize) -> Result<Expr> {
        let mut list = vec![self.and(field, depth)?];
        while self.peek() == Some(&Token::Or) {
            self.pos += 1;
            list.push(self.and(field, depth)?);
        }
        Ok(if list.len() == 1 {
            list.remove(0)
        } else {
            Expr::Or(list)
        })
    }
    fn and(&mut self, field: &str, depth: usize) -> Result<Expr> {
        let mut list = vec![self.term(field, depth)?];
        while !matches!(self.peek(), None | Some(Token::Or | Token::Close(_))) {
            if self.peek() == Some(&Token::And) {
                self.pos += 1;
            }
            list.push(self.term(field, depth)?);
        }
        Ok(if list.len() == 1 {
            list.remove(0)
        } else {
            Expr::And(list)
        })
    }
    fn term(&mut self, field: &str, depth: usize) -> Result<Expr> {
        ensure!(depth < 24, "搜索嵌套超过限制");
        match self.take()? {
            Token::Not => Ok(Expr::Not(Box::new(self.term(field, depth + 1)?))),
            Token::Open('(') => {
                let value = self.or(field, depth + 1)?;
                ensure!(self.take()? == Token::Close(')'), "缺少右括号");
                Ok(value)
            }
            Token::Open('{') => {
                let mut any = Vec::new();
                while !matches!(self.peek(), Some(Token::Close('}'))) {
                    if !any.is_empty() && self.peek() == Some(&Token::Or) {
                        self.pos += 1;
                    }
                    any.push(self.term(field, depth + 1)?);
                }
                self.pos += 1;
                ensure!(!any.is_empty(), "组合中缺少条件");
                Ok(Expr::Or(any))
            }
            Token::Word(s, quoted, whole) => {
                let (k, v) = if let Some((k, v)) = s.split_once(':').filter(|_| !whole) {
                    let k = k.to_ascii_lowercase();
                    if matches!(
                        k.as_str(),
                        "from"
                            | "to"
                            | "cc"
                            | "bcc"
                            | "subject"
                            | "body"
                            | "after"
                            | "before"
                            | "older"
                            | "newer"
                            | "older_than"
                            | "newer_than"
                            | "label"
                            | "category"
                            | "has"
                            | "list"
                            | "filename"
                            | "in"
                            | "is"
                            | "deliveredto"
                            | "size"
                            | "larger"
                            | "smaller"
                            | "rfc822msgid"
                            | "header"
                    ) {
                        (k, v.to_string())
                    } else {
                        (field.into(), s)
                    }
                } else {
                    (field.into(), s)
                };
                if v.is_empty() && !k.is_empty() {
                    return self.term(&k, depth + 1);
                }
                let value = v.strip_prefix('+').unwrap_or(&v).to_owned();
                ensure!(!value.trim().is_empty(), "搜索条件不能为空");
                if quoted && let Some((a, rest)) = value.split_once(" AROUND ") {
                    let (n, b) = rest
                        .split_once(' ')
                        .ok_or_else(|| anyhow::anyhow!("AROUND 需要距离和第二个词"))?;
                    return near(k, a.to_string(), b.to_owned(), n, true);
                }
                if self.peek() == Some(&Token::Around) {
                    self.pos += 1;
                    if let (Token::Word(n, _, _), Token::Word(other, _, _)) =
                        (self.take()?, self.take()?)
                    {
                        return near(k, value, other, &n, false);
                    }
                    bail!("AROUND 需要距离和第二个词")
                }
                Ok(Expr::Term(k, value))
            }
            _ => bail!("请检查运算符或括号"),
        }
    }
}
fn near(field: String, left: String, right: String, n: &str, ordered: bool) -> Result<Expr> {
    let distance = n.parse::<usize>()?;
    ensure!(
        distance <= 10000 && !left.is_empty() && !right.is_empty(),
        "AROUND 距离或词语无效"
    );
    ensure!(
        matches!(
            field.as_str(),
            "" | "subject" | "body" | "from" | "to" | "cc" | "bcc" | "filename"
        ),
        "该字段不能使用 AROUND"
    );
    Ok(Expr::Near {
        field,
        left,
        right,
        distance,
        ordered,
    })
}
pub fn size(value: &str) -> Result<u64> {
    let lower = value.to_ascii_lowercase();
    let text = lower.trim_end_matches('b');
    let (n, scale) = match text.chars().last() {
        Some('k') => (&text[..text.len() - 1], 1024.0),
        Some('m') => (&text[..text.len() - 1], 1048576.0),
        Some('g') => (&text[..text.len() - 1], 1073741824.0),
        _ => (text, 1.0),
    };
    let bytes = n.parse::<f64>()? * scale;
    ensure!(
        bytes.is_finite() && bytes >= 0. && bytes <= i64::MAX as f64,
        "文件大小不正确"
    );
    Ok(bytes as u64)
}
pub fn date(s: &str, relative: bool, base: DateTime<Local>) -> Result<i64> {
    if relative {
        let unit = s
            .chars()
            .last()
            .ok_or_else(|| anyhow::anyhow!("缺少时间单位"))?;
        let n = s[..s.len() - unit.len_utf8()].parse::<u32>()?;
        ensure!(n > 0 && n <= 100000, "相对日期超出范围");
        let time = match unit {
            'd' => base.checked_sub_days(Days::new(n as u64)),
            'm' => base.checked_sub_months(Months::new(n)),
            'y' => base.checked_sub_months(Months::new(n * 12)),
            _ => bail!("请使用 d、m 或 y"),
        };
        return Ok(time.ok_or_else(|| anyhow::anyhow!("无效日期"))?.timestamp());
    }
    if let Ok(ts) = s.parse::<i64>() {
        return Ok(ts);
    }
    for pattern in ["%Y/%m/%d", "%Y-%m-%d", "%m/%d/%Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(s, pattern)
            && let Some(dt) = d
                .and_hms_opt(0, 0, 0)
                .and_then(|dt| Local.from_local_datetime(&dt).earliest())
        {
            return Ok(dt.timestamp());
        }
    }
    bail!("日期格式应为 YYYY/MM/DD")
}
pub fn user_datetime(text: &str) -> Result<i64> {
    let d = chrono::NaiveDateTime::parse_from_str(text.trim(), "%Y-%m-%d %H:%M")?;
    let dt = Local
        .from_local_datetime(&d)
        .single()
        .ok_or_else(|| anyhow::anyhow!("本地时间无效或存在夏令时歧义"))?;
    ensure!(dt.timestamp() > crate::model::now(), "请选择未来时间");
    Ok(dt.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nesting() {
        assert!(
            matches!(parse("subject:(A OR B) -{from:X to:Y}").unwrap(),Expr::And(v) if v.len()==2)
        );
        assert!(matches!(
            parse("foo AROUND 3 bar").unwrap(),
            Expr::Near { ordered: false, .. }
        ));
        assert!(matches!(
            parse("\"foo AROUND 3 bar\"").unwrap(),
            Expr::Near { ordered: true, .. }
        ));
        assert!(parse("foo OR").is_err());
        assert!(parse("({})").is_err());
        assert!(parse("subject:").is_err());
        assert!(parse(&"-".repeat(4000)).is_err());
        assert!(parse("from:me OR (label:sub -in:trash)").is_ok());
        assert_eq!(size("1.5M").unwrap(), 1572864);
        assert!(size("NaN").is_err());
        assert!(date("2024/02/31", false, Local::now()).is_err());
    }
}
