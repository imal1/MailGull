use super::{Auth, Client, Config, Receive};
use crate::{
    model::{Settings, now},
    native, oauth,
    store::{Store, account_path},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

pub enum Credential {
    Password { incoming: String, outgoing: String },
    Microsoft,
    Google(PathBuf),
}
#[derive(Serialize, Deserialize)]
enum Protected {
    Password {
        incoming: String,
        outgoing: String,
    },
    Oauth {
        refresh: String,
        client_secret: String,
    },
}
struct Live {
    token: String,
    expires: i64,
}

// Serialize key rotation per account. A slow OAuth provider must not delay
// an unrelated account's IMAP, SMTP or Keychain access.
type Session = Arc<Mutex<BTreeMap<String, Live>>>;
fn session(account: &str) -> Result<Session> {
    static LIVE: OnceLock<Mutex<BTreeMap<String, Session>>> = OnceLock::new();
    let mut accounts = LIVE
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| anyhow::anyhow!("无法访问登录状态"))?;
    Ok(accounts.entry(account.to_owned()).or_default().clone())
}
pub(super) fn scopes(cfg: &Config) -> &'static str {
    if cfg.auth == Auth::Google {
        return "https://mail.google.com/";
    }
    match cfg.receive {
        Receive::Imap => {
            "offline_access https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send"
        }
        Receive::Pop3 => {
            "offline_access https://outlook.office.com/POP.AccessAsUser.All https://outlook.office.com/SMTP.Send"
        }
    }
}
fn token_request(cfg: &Config, secret: &str, extra: &[(&str, &str)]) -> Result<oauth::Tokens> {
    let mut fields = vec![("client_id", cfg.client_id.as_str())];
    let tenant = if cfg.auth == Auth::Microsoft {
        fields.push(("scope", scopes(cfg)));
        Some(cfg.tenant.as_str())
    } else {
        fields.push(("client_secret", secret));
        None
    };
    fields.extend_from_slice(extra);
    oauth::exchange(tenant, oauth::payload(&fields))
}
fn cache(tokens: &oauth::Tokens) -> Live {
    Live {
        token: tokens.access_token.clone(),
        expires: now() + tokens.expires_in.clamp(0, 86400),
    }
}

pub(super) fn load(account: &str, cfg: &Config) -> Result<Client> {
    let mut checked = cfg.clone();
    checked.normalize(account)?;
    ensure!(&checked == cfg, "服务器配置已更改，请重新登录");
    let key = cfg.key(account)?;
    let state = session(account)?;
    let mut live = state
        .lock()
        .map_err(|_| anyhow::anyhow!("无法访问登录状态"))?;
    if let Some(entry) = live.get(&key).filter(|v| v.expires > now() + 90) {
        return Client::new(account, cfg.clone(), entry.token.clone(), String::new());
    }
    let stored = native::secret(&key)?.context("未找到邮箱登录凭据，请重新连接")?;
    match serde_json::from_str::<Protected>(&stored).context("邮箱凭据不可用，请重新连接")?
    {
        Protected::Password { incoming, outgoing } => {
            ensure!(cfg.auth == Auth::Password, "请重新授权");
            Client::new(account, cfg.clone(), incoming, outgoing)
        }
        Protected::Oauth {
            refresh,
            client_secret,
        } => {
            ensure!(cfg.auth != Auth::Password, "请重新授权");
            let result = token_request(
                cfg,
                &client_secret,
                &[("grant_type", "refresh_token"), ("refresh_token", &refresh)],
            )?;
            if !result.refresh_token.is_empty() && refresh != result.refresh_token {
                native::put_secret(
                    &key,
                    &serde_json::to_string(&Protected::Oauth {
                        refresh: result.refresh_token.clone(),
                        client_secret,
                    })?,
                )?;
            }
            live.insert(key, cache(&result));
            Client::new(account, cfg.clone(), result.access_token, String::new())
        }
    }
}

pub(super) fn check_binding(db: &Store, address: &str, cfg: &Config) -> Result<Option<String>> {
    if db.get("settings")?.is_none() {
        return Ok(None);
    }
    let current = db.settings()?;
    ensure!(current.account == address, "本地邮箱身份不匹配");
    let old = current
        .mail
        .context("该邮箱已有 Gmail API 缓存，请通过连接 Gmail 重新授权")?;
    if &old != cfg {
        let waiting: bool = db
            .conn
            .query_row("SELECT EXISTS(SELECT 1 FROM work)", [], |r| r.get(0))?;
        ensure!(!waiting, "更换服务器前请先处理发件箱和待同步的变更");
    }
    Ok(Some(old.key(address)?))
}
/// Probe both encrypted sessions first. Testing never modifies the account,
/// the Keychain or the send queue, and never issues an SMTP MAIL command.
pub fn connect(address: &str, mut cfg: Config, credential: Credential, save: bool) -> Result<()> {
    let address = address.trim().to_lowercase();
    let secret = match &credential {
        Credential::Google(file) => {
            ensure!(cfg.auth == Auth::Google, "请先选择 Google 授权");
            let client = oauth::desktop(file)?;
            cfg.client_id = client.client_id;
            client.client_secret
        }
        Credential::Microsoft => {
            ensure!(cfg.auth == Auth::Microsoft, "请先选择 Microsoft 授权");
            String::new()
        }
        Credential::Password { .. } => {
            ensure!(cfg.auth == Auth::Password, "该服务需要 OAuth 授权");
            String::new()
        }
    };
    cfg.normalize(&address)?;
    let path = account_path(&address);
    if save && path.exists() {
        check_binding(&Store::open(&path)?, &address, &cfg)?;
    }
    let (user, smtp, protected, token) = match credential {
        Credential::Password {
            incoming,
            mut outgoing,
        } => {
            if !cfg.separate_password {
                outgoing.clear()
            }
            (
                incoming.clone(),
                outgoing.clone(),
                Protected::Password { incoming, outgoing },
                None,
            )
        }
        _ => {
            let tenant = (cfg.auth == Auth::Microsoft).then_some(cfg.tenant.as_str());
            let grant = oauth::request_code(&cfg.client_id, scopes(&cfg), tenant, &address)?;
            let tokens = token_request(
                &cfg,
                &secret,
                &[
                    ("code", &grant.code),
                    ("code_verifier", &grant.verifier),
                    ("grant_type", "authorization_code"),
                    ("redirect_uri", &grant.redirect),
                ],
            )?;
            ensure!(
                !save || !tokens.refresh_token.is_empty(),
                "未得到离线访问许可，请重新授权"
            );
            let live = cache(&tokens);
            (
                tokens.access_token,
                String::new(),
                Protected::Oauth {
                    refresh: tokens.refresh_token,
                    client_secret: secret,
                },
                Some(live),
            )
        }
    };
    let client = Client::new(&address, cfg.clone(), user, smtp)?;
    client.check()?;
    if !save {
        return Ok(());
    }
    let key = cfg.key(&address)?;
    let db = Store::open(&path)?;
    let state = session(&address)?;
    let mut live = state
        .lock()
        .map_err(|_| anyhow::anyhow!("无法访问登录状态"))?;
    let old = check_binding(&db, &address, &cfg)?;
    let previous = native::secret(&key)?;
    native::put_secret(&key, &serde_json::to_string(&protected)?)?;
    let commit = db.transaction(|db| {
        check_binding(db, &address, &cfg)?;
        let mut settings = if old.is_some() {
            db.settings()?
        } else {
            Settings::with_account(&address)
        };
        settings.mail = Some(cfg);
        db.save_settings(&settings)
    });
    if let Err(e) = commit {
        if let Some(value) = previous {
            native::put_secret(&key, &value)?
        } else {
            native::delete_secret(&key)?
        }
        return Err(e);
    }
    if let Some(old) = old.filter(|v| v != &key) {
        live.remove(&old);
        native::delete_secret(&old)?;
    }
    live.remove(&key);
    if let Some(value) = token {
        live.insert(key, value);
    }
    Ok(())
}
pub fn disconnect(s: &Settings) -> Result<()> {
    let key = s.mail.as_ref().context("未连接普通邮箱")?.key(&s.account)?;
    let state = session(&s.account)?;
    let mut live = state
        .try_lock()
        .map_err(|_| anyhow::anyhow!("正在更新该邮箱凭据，请稍后再断开"))?;
    native::delete_secret(&key)?;
    live.remove(&key);
    Ok(())
}
pub fn test_saved(s: &Settings) -> Result<()> {
    load(&s.account, s.mail.as_ref().context("没有已保存的服务器")?)?.check()
}
