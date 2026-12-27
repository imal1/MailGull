use super::{
    Auth, Tls,
    wire::{Login, Wire},
};
use crate::mime::MAIL_LIMIT;
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, HashSet};

pub(super) struct Pop {
    w: Wire,
}
pub(super) struct Item {
    pub seq: u32,
    pub size: usize,
    pub uid: Option<String>,
}
fn ok(line: &str) -> bool {
    line.split_ascii_whitespace()
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("+OK"))
}
fn err(line: &str) -> bool {
    line.split_ascii_whitespace()
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("-ERR"))
}
fn expect(line: &str, stage: &str) -> Result<()> {
    ensure!(ok(line), "POP3 {stage}失败，请检查协议开关和授权信息");
    Ok(())
}
impl Pop {
    pub fn login(l: &Login<'_>) -> Result<Self> {
        let mut w = Wire::connect(l)?;
        expect(&w.line()?, "连接")?;
        if l.endpoint.tls == Tls::StartTls {
            w.command("STLS")?;
            expect(&w.line()?, "升级加密")?;
            w = w.upgrade(l)?;
        }
        w.secure()?;
        if l.oauth() {
            if l.auth == Auth::Microsoft {
                w.command("AUTH XOAUTH2")?;
                let response = w.line()?;
                ensure!(
                    response == "+" || response.starts_with("+ "),
                    "POP3 OAuth 未启用"
                );
                w.command(&l.sasl())?;
            } else {
                w.command(&format!("AUTH XOAUTH2 {}", l.sasl()))?;
            }
            let mut answer = w.line()?;
            if answer == "+" || answer.starts_with("+ ") {
                w.command("")?;
                answer = w.line()?;
            }
            expect(&answer, "OAuth 登录")?;
        } else {
            w.command(&format!("USER {}", l.endpoint.login))?;
            expect(&w.line()?, "用户名验证")?;
            w.command(&format!("PASS {}", l.secret))?;
            expect(&w.line()?, "登录")?;
        }
        Ok(Self { w })
    }
    pub fn stat(&mut self) -> Result<u32> {
        self.w.command("STAT")?;
        let line = self.w.line()?;
        expect(&line, "状态查询")?;
        let count = line
            .split_ascii_whitespace()
            .nth(1)
            .and_then(|v| v.parse::<u32>().ok())
            .context("POP3 邮件数量无效")?;
        ensure!(count <= 2_000_000, "POP3 单次同步超过邮箱数量上限");
        Ok(count)
    }
    pub fn entries(&mut self) -> Result<Vec<Item>> {
        let count = self.stat()?;
        if count == 0 {
            return Ok(Vec::new());
        }
        self.w.command("LIST")?;
        expect(&self.w.line()?, "邮件列表")?;
        let mut rows = BTreeMap::new();
        loop {
            let line = self.w.line()?;
            if line == "." {
                break;
            }
            let mut fields = line.split_ascii_whitespace();
            let seq = fields
                .next()
                .and_then(|n| n.parse::<u32>().ok())
                .context("POP3 邮件编号无效")?;
            let size = fields
                .next()
                .and_then(|n| n.parse::<usize>().ok())
                .context("POP3 大小无效")?;
            ensure!(
                (1..=count).contains(&seq)
                    && rows
                        .insert(
                            seq,
                            Item {
                                seq,
                                size,
                                uid: None
                            }
                        )
                        .is_none(),
                "POP3 列表编号重复或越界"
            );
        }
        ensure!(rows.len() == count as usize, "POP3 列表不完整，已暂停同步");
        self.w.command("UIDL")?;
        let response = self.w.line()?;
        if !err(&response) {
            expect(&response, "唯一编号查询")?;
            let mut keys = HashSet::new();
            loop {
                let line = self.w.line()?;
                if line == "." {
                    break;
                }
                let mut fields = line.split_ascii_whitespace();
                let item = fields
                    .next()
                    .and_then(|s| s.parse::<u32>().ok())
                    .and_then(|n| rows.get_mut(&n))
                    .context("POP3 UIDL 未对应到邮件")?;
                let key = fields.next().context("POP3 UIDL 为空")?;
                ensure!(
                    item.uid.is_none()
                        && key.len() <= 512
                        && key.bytes().all(|c| c.is_ascii_graphic())
                        && keys.insert(key.to_owned()),
                    "POP3 UIDL 异常，未更新游标"
                );
                item.uid = Some(key.to_owned());
            }
            ensure!(keys.len() == rows.len(), "POP3 UIDL 响应不完整，未更新游标");
        }
        Ok(rows.into_values().rev().collect())
    }
    fn block(&mut self, limit: usize) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        loop {
            let line = self
                .w
                .read_bytes(limit.saturating_sub(bytes.len()).saturating_add(3))?;
            if line == b"." {
                break;
            }
            let line = line.strip_prefix(b".").unwrap_or(&line);
            ensure!(bytes.len() + line.len() + 2 <= limit, "POP3 数据超过限制");
            bytes.extend_from_slice(line);
            bytes.extend_from_slice(b"\r\n");
        }
        Ok(bytes)
    }
    pub fn headers(&mut self, n: u32) -> Result<Option<Vec<u8>>> {
        self.w.command(&format!("TOP {n} 0"))?;
        let response = self.w.line()?;
        if err(&response) {
            return Ok(None);
        }
        expect(&response, "邮件头查询")?;
        self.block(1024 * 1024).map(Some)
    }
    pub fn get(&mut self, n: u32) -> Result<Vec<u8>> {
        self.w.command(&format!("RETR {n}"))?;
        expect(&self.w.line()?, "邮件下载")?;
        self.block(MAIL_LIMIT)
    }
    // Never issue DELE. POP retrieval is deliberately non-destructive.
    pub fn quit(mut self) {
        let _ = self.w.command("QUIT");
    }
}
