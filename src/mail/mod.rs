//! Direct mail protocols. Only provisioned accounts enter this module.
//! Gmail REST credentials and tasks are never used as protocol credentials.
mod credentials;
mod folders;
mod imap;
mod pop;
mod profiles;
mod queue;
mod smtp;
mod sync;
mod wire;
#[cfg(any(test, feature = "ui-tests"))]
pub use credentials::test_saved;
pub use credentials::{Credential, connect, disconnect};
pub use folders::{destinations, keep_local, move_to};
pub use profiles::{Auth, Config, Endpoint, Provider, Receive, Tls};
pub use queue::{Delivery, check_uncertain};
pub use sync::{Stats, sync};

use anyhow::{Result, ensure};
use std::sync::Arc;
use wire::Login;

pub fn microsoft_client_id() -> Option<&'static str> {
    option_env!("MAILGULL_MICROSOFT_CLIENT_ID").filter(|id| profiles::is_guid(id))
}

pub(crate) fn tenant_valid(t: &str) -> bool {
    matches!(t, "common" | "organizations" | "consumers") || profiles::is_guid(t)
}

struct Client {
    account: String,
    cfg: Config,
    user_secret: String,
    smtp_secret: String,
    tls: Arc<rustls::ClientConfig>,
}
impl Client {
    fn new(account: &str, mut cfg: Config, secret: String, smtp: String) -> Result<Self> {
        cfg.normalize(account)?;
        ensure!(
            profiles::safe(&secret) && !secret.is_empty() && secret.len() < 32_768,
            "请填写有效的密码或客户端授权码"
        );
        if cfg.separate_password {
            ensure!(
                !smtp.is_empty() && profiles::safe(&smtp) && smtp.len() < 32768,
                "请填写有效的 SMTP 登录凭据"
            );
        }
        Ok(Self {
            account: account.to_owned(),
            cfg,
            user_secret: secret,
            smtp_secret: smtp,
            tls: wire::tls_config()?,
        })
    }
    fn login(&self, outgoing: bool) -> Login<'_> {
        Login {
            endpoint: if outgoing {
                &self.cfg.outgoing
            } else {
                &self.cfg.incoming
            },
            auth: self.cfg.auth,
            secret: if outgoing && self.cfg.separate_password {
                &self.smtp_secret
            } else {
                &self.user_secret
            },
            tls: self.tls.clone(),
        }
    }
    fn check(&self) -> Result<()> {
        use anyhow::Context;
        let receive = self.login(false);
        match self.cfg.receive {
            Receive::Imap => {
                let mut session =
                    imap::Imap::login(&receive).map_err(|e| anyhow::anyhow!("IMAP · {e}"))?;
                session
                    .select("INBOX", true)
                    .context("IMAP 无法读取收件箱")?;
                session.quit();
            }
            Receive::Pop3 => {
                let mut session =
                    pop::Pop::login(&receive).map_err(|e| anyhow::anyhow!("POP3 · {e}"))?;
                session.stat().context("POP3 无法读取邮箱状态")?;
                session.quit();
            }
        }
        smtp::Smtp::login(&self.login(true))
            .map_err(|e| anyhow::anyhow!("收信正常，发信验证未通过 · {e}"))?
            .quit();
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/mail/mod.rs"]
mod tests;
