use crate::{
    model::*,
    native,
    store::{Store, account_path},
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    time::{Duration, Instant},
};
use url::{Url, form_urlencoded};

#[derive(Deserialize)]
pub(crate) struct Desktop {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
}
#[derive(Deserialize)]
struct File {
    installed: Desktop,
}
#[derive(Deserialize)]
pub(crate) struct Tokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    pub expires_in: i64,
}
pub(crate) fn payload(items: &[(&str, &str)]) -> String {
    form_urlencoded::Serializer::new(String::new())
        .extend_pairs(items.iter().copied())
        .finish()
}
fn obtain(body: String) -> Result<Tokens> {
    exchange(None, body)
}
pub(crate) fn exchange(tenant: Option<&str>, body: String) -> Result<Tokens> {
    let url = if let Some(tenant) = tenant {
        ensure!(crate::mail::tenant_valid(tenant), "无效的 Microsoft 租户");
        format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token")
    } else {
        "https://oauth2.googleapis.com/token".to_owned()
    };
    let response = native::request(
        "POST",
        &url,
        "",
        "application/x-www-form-urlencoded",
        body.as_bytes(),
        None,
    )?;
    ensure!(
        response.status == 200,
        "登录凭据无效或已过期，请重新授权（HTTP {}）",
        response.status
    );
    Ok(serde_json::from_slice(&response.bytes)?)
}
fn parse_callback(line: &str, state: &str) -> Result<String> {
    let path = line
        .strip_prefix("GET ")
        .and_then(|r| r.split_once(' '))
        .map(|(p, _)| p)
        .context("授权回调格式错误")?;
    ensure!(path.starts_with("/?"), "授权回调路径无效");
    let url = Url::parse(&format!("http://127.0.0.1{path}"))?;
    let field = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    ensure!(field("state").as_deref() == Some(state), "授权请求不匹配");
    ensure!(field("error").is_none(), "已取消授权");
    field("code")
        .filter(|v| !v.is_empty())
        .context("授权服务未返回授权码")
}
pub(crate) fn desktop(file: &Path) -> Result<Desktop> {
    ensure!(
        file.metadata()?.len() < 65536,
        "请选择 Google 桌面客户端配置 JSON"
    );
    let config: File = serde_json::from_slice(&std::fs::read(file)?)
        .context("请选择 Google 桌面客户端配置 JSON，需含 installed 字段")?;
    let desktop = config.installed;
    ensure!(
        desktop.client_id.ends_with(".apps.googleusercontent.com"),
        "请检查 OAuth 客户端 ID"
    );
    Ok(desktop)
}
pub(crate) struct Grant {
    pub code: String,
    pub verifier: String,
    pub redirect: String,
}
pub(crate) fn request_code(
    client: &str,
    scope: &str,
    tenant: Option<&str>,
    login: &str,
) -> Result<Grant> {
    let state = unique();
    let verifier = format!("{}{}", unique(), unique());
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let host = if tenant.is_some() {
        "localhost"
    } else {
        "127.0.0.1"
    };
    let redirect = format!("http://{host}:{}/", listener.local_addr()?.port());
    let mut fields = vec![
        ("client_id", client),
        ("response_type", "code"),
        ("redirect_uri", &redirect),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("scope", scope),
    ];
    let base = if let Some(t) = tenant {
        ensure!(crate::mail::tenant_valid(t), "无效的 Microsoft 租户");
        if !login.is_empty() {
            fields.push(("login_hint", login));
        }
        format!("https://login.microsoftonline.com/{t}/oauth2/v2.0/authorize")
    } else {
        fields.push(("access_type", "offline"));
        fields.push(("prompt", "consent select_account"));
        "https://accounts.google.com/o/oauth2/v2/auth".to_string()
    };
    native::open_https(&format!("{base}?{}", payload(&fields)))?;
    let start = Instant::now();
    let code = loop {
        ensure!(
            start.elapsed() < Duration::from_secs(240),
            "登录超时，请重新连接"
        );
        match listener.accept() {
            Ok((mut stream, peer)) => {
                if !peer.ip().is_loopback() {
                    continue;
                }
                stream.set_read_timeout(Some(Duration::from_secs(3)))?;
                let mut reader = BufReader::with_capacity(8192, &stream);
                let mut line = String::new();
                use std::io::Read;
                if reader.by_ref().take(8192).read_line(&mut line).is_err() {
                    continue;
                }
                let result = parse_callback(&line, &state);
                let msg = if result.is_ok() {
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n已收到授权，请返回 MailGull。"
                } else {
                    "HTTP/1.1 400 Bad Request\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nInvalid callback."
                };
                let _ = stream.write_all(msg.as_bytes());
                if line.contains("error=access_denied") && line.contains(&state) {
                    bail!("已取消授权");
                }
                if let Ok(code) = result {
                    break code;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(60))
            }
            Err(e) => return Err(e.into()),
        }
    };
    Ok(Grant {
        code,
        verifier,
        redirect,
    })
}
pub fn authorize(file: &Path) -> Result<String> {
    let desktop = desktop(file)?;
    let Grant {
        code,
        verifier,
        redirect,
    } = request_code(
        &desktop.client_id,
        "https://www.googleapis.com/auth/gmail.modify https://www.googleapis.com/auth/gmail.settings.basic",
        None,
        "",
    )?;
    let tokens = obtain(payload(&[
        ("client_id", &desktop.client_id),
        ("client_secret", &desktop.client_secret),
        ("code", &code),
        ("code_verifier", &verifier),
        ("grant_type", "authorization_code"),
        ("redirect_uri", &redirect),
    ]))?;
    let profile = native::request(
        "GET",
        "https://gmail.googleapis.com/gmail/v1/users/me/profile",
        &tokens.access_token,
        "",
        &[],
        None,
    )?
    .json()?;
    let address = profile["emailAddress"]
        .as_str()
        .context("无法取得 Gmail 账号")?
        .to_lowercase();
    ensure!(
        crate::mime::validate_address(&address),
        "Google 返回了无法识别的邮箱地址"
    );
    ensure!(
        !tokens.refresh_token.is_empty(),
        "没有取得离线授权，请重新连接 Google 账号"
    );
    let db = Store::open(&account_path(&address))?;
    let mut settings = if db.get("settings")?.is_some() {
        db.settings()?
    } else {
        Settings::with_account(&address)
    };
    ensure!(settings.account == address, "账号与本地缓存不匹配");
    ensure!(
        settings.mail.is_none(),
        "这个地址已有普通邮箱缓存，请从普通邮箱设置重新连接"
    );
    settings.oauth_client_id = desktop.client_id;
    let private = serde_json::to_string(&(desktop.client_secret, tokens.refresh_token))?;
    native::put_secret(&format!("gmail:{address}"), &private)?;
    db.save_settings(&settings)?;
    Ok(address)
}

pub struct Access {
    pub account: String,
    client: String,
    token: String,
    expires: i64,
}
impl Access {
    pub fn new(s: &Settings) -> Self {
        Self {
            account: s.account.clone(),
            client: s.oauth_client_id.clone(),
            token: String::new(),
            expires: 0,
        }
    }
    pub fn expire(&mut self) {
        self.expires = 0;
    }
    pub fn token(&mut self) -> Result<&str> {
        if self.expires < now() + 90 {
            let raw = native::secret(&format!("gmail:{}", self.account))?
                .context("请重新连接 Google 账号")?;
            let (secret, refresh): (String, String) = serde_json::from_str(&raw)?;
            let tokens = obtain(payload(&[
                ("client_id", &self.client),
                ("client_secret", &secret),
                ("refresh_token", &refresh),
                ("grant_type", "refresh_token"),
            ]))?;
            self.expires = now() + tokens.expires_in;
            self.token = tokens.access_token;
            if !tokens.refresh_token.is_empty() && tokens.refresh_token != refresh {
                native::put_secret(
                    &format!("gmail:{}", self.account),
                    &serde_json::to_string(&(secret, tokens.refresh_token))?,
                )?;
            }
        }
        Ok(&self.token)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matching_loopback() {
        assert_eq!(
            parse_callback("GET /?state=x&code=a%2Fb HTTP/1.1", "x").unwrap(),
            "a/b"
        );
        for line in [
            "GET /?state=wrong&code=a HTTP/1.1",
            "GET //foreign/?state=x&code=a HTTP/1.1",
            "POST /?state=x&code=x HTTP/1.1",
            "GET /?error=access_denied&state=x HTTP/1.1",
        ] {
            assert!(parse_callback(line, "x").is_err());
        }
    }
}
