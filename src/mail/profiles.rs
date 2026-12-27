use crate::mime;
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Provider {
    Qq,
    N163,
    N126,
    Yeah,
    Outlook,
    Microsoft365,
    Icloud,
    Tencent,
    Netease,
    Alibaba,
    Google,
    #[default]
    Custom,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Receive {
    #[default]
    Imap,
    Pop3,
}
impl Receive {
    pub fn name(self) -> &'static str {
        match self {
            Self::Imap => "IMAP",
            Self::Pop3 => "POP3",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Tls {
    #[default]
    Implicit,
    StartTls,
}
impl Tls {
    pub fn name(self) -> &'static str {
        match self {
            Self::Implicit => "SSL/TLS",
            Self::StartTls => "STARTTLS",
        }
    }
    pub fn port(self, incoming: Option<Receive>) -> u16 {
        match (self, incoming) {
            (Self::Implicit, Some(Receive::Imap)) => 993,
            (Self::Implicit, Some(Receive::Pop3)) => 995,
            (Self::StartTls, Some(Receive::Imap)) => 143,
            (Self::StartTls, Some(Receive::Pop3)) => 110,
            (Self::Implicit, None) => 465,
            (Self::StartTls, None) => 587,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Auth {
    #[default]
    Password,
    Microsoft,
    Google,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub tls: Tls,
    pub login: String,
}
impl Endpoint {
    pub fn normalize(&mut self) -> Result<()> {
        self.login = self.login.trim().to_string();
        self.host = host(self.host.trim())?;
        ensure!(self.port > 0, "请输入有效的端口号（1–65535）");
        ensure!(
            !self.login.is_empty() && self.login.len() <= 512 && safe(&self.login),
            "请检查登录名"
        );
        Ok(())
    }
    pub(crate) fn netease(&self) -> bool {
        matches!(
            self.host.as_str(),
            "imap.163.com"
                | "imap.126.com"
                | "imap.yeah.net"
                | "imap.qiye.163.com"
                | "imaphz.qiye.163.com"
        )
    }
}

fn host(input: &str) -> Result<String> {
    ensure!(
        !input.is_empty()
            && input.len() <= 255
            && !input
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || "/\\?#@%".contains(c)),
        "请输入服务器域名或 IP，不含协议和路径"
    );
    if let Ok(addr) = input.parse::<std::net::IpAddr>() {
        return Ok(addr.to_string());
    }
    let name = match url::Host::parse(input).map_err(|_| anyhow::anyhow!("服务器域名格式不正确"))?
    {
        url::Host::Domain(s) => s,
        url::Host::Ipv4(v) => v.to_string(),
        url::Host::Ipv6(v) => v.to_string(),
    };
    ensure!(
        name.len() <= 253
            && name.split('.').all(|s| !s.is_empty()
                && s.len() <= 63
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
        "服务器域名格式不正确"
    );
    Ok(name)
}
pub(super) fn safe(s: &str) -> bool {
    !s.chars().any(char::is_control)
}

/// Non-secret account settings. Authentication material is kept in the local Keychain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Config {
    pub provider: Provider,
    pub receive: Receive,
    pub incoming: Endpoint,
    pub outgoing: Endpoint,
    pub auth: Auth,
    pub client_id: String,
    #[serde(default)]
    pub tenant: String,
    pub separate_password: bool,
    /// Save a copy using IMAP APPEND when the SMTP service does not file it automatically.
    pub append_sent: bool,
}

impl Provider {
    pub const ALL: [Self; 12] = [
        Self::Qq,
        Self::N163,
        Self::N126,
        Self::Outlook,
        Self::Icloud,
        Self::Google,
        Self::Tencent,
        Self::Netease,
        Self::Alibaba,
        Self::Microsoft365,
        Self::Yeah,
        Self::Custom,
    ];
    pub fn detect(address: &str) -> Self {
        let domain = address
            .trim()
            .rsplit_once('@')
            .map_or("", |(_, domain)| domain);
        match domain.to_ascii_lowercase().as_str() {
            "qq.com" | "foxmail.com" | "vip.qq.com" => Self::Qq,
            "163.com" => Self::N163,
            "126.com" => Self::N126,
            "yeah.net" => Self::Yeah,
            "outlook.com" | "outlook.cn" | "hotmail.com" | "live.com" | "msn.com"
            | "hotmail.co.uk" | "outlook.jp" | "live.cn" => Self::Outlook,
            "icloud.com" | "me.com" | "mac.com" => Self::Icloud,
            "gmail.com" | "googlemail.com" => Self::Google,
            "exmail.qq.com" => Self::Tencent,
            "qiye.163.com" => Self::Netease,
            "qiye.aliyun.com" | "aliyun.com" => Self::Alibaba,
            d if d.ends_with(".onmicrosoft.com") => Self::Microsoft365,
            _ => Self::Custom,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Qq => "QQ / Foxmail",
            Self::N163 => "网易 163",
            Self::N126 => "网易 126",
            Self::Yeah => "Yeah.net",
            Self::Outlook => "Outlook",
            Self::Microsoft365 => "Microsoft 365",
            Self::Icloud => "iCloud",
            Self::Tencent => "腾讯企业邮",
            Self::Netease => "网易企业邮",
            Self::Alibaba => "阿里邮箱",
            Self::Google => "Gmail 协议",
            Self::Custom => "自定义",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Self::Qq | Self::N163 | Self::N126 | Self::Yeah => {
                "请先在网页邮箱开启收发协议并生成客户端授权码。"
            }
            Self::Outlook | Self::Microsoft365 => {
                "请启用所选协议及 SMTP AUTH，使用已注册的桌面应用 ID 授权。"
            }
            Self::Icloud => "iCloud 仅支持 IMAP。请使用 Apple 账户生成的 App 专用密码。",
            Self::Google => {
                "可用 Google 桌面 OAuth 或应用专用密码。使用 Gmail API 可获得完整标签同步。"
            }
            Self::Netease | Self::Tencent | Self::Alibaba => {
                "请核对企业管理员提供的服务器地址、加密端口及授权方式。"
            }
            Self::Custom => "自动填写的域名仅为建议。请先与服务商核对收发服务器，再输入凭据。",
        }
    }
    pub fn config(self, address: &str, mut receive: Receive) -> Config {
        let address = address.trim();
        let (local, domain) = address.rsplit_once('@').unwrap_or(("", ""));
        let domain = domain.to_ascii_lowercase();
        if self == Self::Icloud {
            receive = Receive::Imap;
        }
        let suffix = match self {
            Self::Qq => "qq.com",
            Self::N163 => "163.com",
            Self::N126 => "126.com",
            Self::Yeah => "yeah.net",
            Self::Netease => "qiye.163.com",
            Self::Tencent => "exmail.qq.com",
            Self::Google => "gmail.com",
            Self::Alibaba if domain == "aliyun.com" => "aliyun.com",
            Self::Alibaba => "qiye.aliyun.com",
            Self::Icloud => "mail.me.com",
            Self::Custom => &domain,
            Self::Outlook | Self::Microsoft365 => "office365.com",
        };
        let microsoft = matches!(self, Self::Outlook | Self::Microsoft365);
        let incoming = if microsoft {
            "outlook.office365.com".to_owned()
        } else if self == Self::Alibaba && domain == "aliyun.com" && receive == Receive::Pop3 {
            "pop3.aliyun.com".to_owned()
        } else if suffix.is_empty() {
            String::new()
        } else {
            format!(
                "{}.{suffix}",
                if receive == Receive::Imap {
                    "imap"
                } else {
                    "pop"
                }
            )
        };
        let outgoing = match self {
            Self::Outlook => "smtp-mail.outlook.com".to_string(),
            _ if suffix.is_empty() => String::new(),
            _ => format!("smtp.{suffix}"),
        };
        let tls = if microsoft || self == Self::Icloud {
            Tls::StartTls
        } else {
            Tls::Implicit
        };
        Config {
            provider: self,
            receive,
            incoming: Endpoint {
                host: incoming,
                port: Tls::Implicit.port(Some(receive)),
                tls: Tls::Implicit,
                login: if self == Self::Icloud { local } else { address }.into(),
            },
            outgoing: Endpoint {
                host: outgoing,
                port: if self == Self::Netease {
                    994
                } else {
                    tls.port(None)
                },
                tls,
                login: address.into(),
            },
            auth: if microsoft {
                Auth::Microsoft
            } else if self == Self::Google {
                Auth::Google
            } else {
                Auth::Password
            },
            client_id: String::new(),
            tenant: if self == Self::Microsoft365 {
                "organizations"
            } else {
                "common"
            }
            .into(),
            separate_password: false,
            append_sent: self == Self::Custom && receive == Receive::Imap,
        }
    }
}
impl Config {
    pub fn normalize(&mut self, address: &str) -> Result<()> {
        ensure!(
            mime::validate_address(address) && !address.eq_ignore_ascii_case("demo@mailgull.test"),
            "请输入有效的邮箱地址"
        );
        host(address.rsplit_once('@').unwrap().1)?;
        self.incoming.normalize()?;
        self.outgoing.normalize()?;
        if self.receive == Receive::Pop3 {
            ensure!(
                self.provider != Provider::Icloud && self.incoming.host != "imap.mail.me.com",
                "iCloud 不支持 POP3"
            );
            self.append_sent = false;
        }
        self.client_id = self.client_id.trim().into();
        if self.auth == Auth::Password {
            self.client_id.clear();
            self.tenant.clear();
            ensure!(
                !matches!(self.provider, Provider::Outlook | Provider::Microsoft365),
                "请使用 Microsoft OAuth 授权"
            );
            return Ok(());
        }
        self.separate_password = false;
        let src = &self.incoming;
        let dst = &self.outgoing;
        ensure!(
            src.login.eq_ignore_ascii_case(address) && dst.login.eq_ignore_ascii_case(address),
            "OAuth 登录名必须与邮箱地址一致"
        );
        let implicit =
            src.tls == Tls::Implicit && src.port == Tls::Implicit.port(Some(self.receive));
        let upgrade = dst.tls == Tls::StartTls && dst.port == 587;
        match self.auth {
            Auth::Microsoft => {
                self.tenant = self.tenant.trim().to_ascii_lowercase();
                if self.tenant.is_empty() {
                    self.tenant = "common".into()
                }
                ensure!(
                    is_guid(&self.client_id),
                    "请填写 Microsoft 桌面应用的客户端 ID"
                );
                ensure!(
                    matches!(
                        self.tenant.as_str(),
                        "common" | "organizations" | "consumers"
                    ) || is_guid(&self.tenant),
                    "租户应为 common、organizations、consumers 或租户 ID"
                );
                ensure!(
                    implicit
                        && src.host == "outlook.office365.com"
                        && matches!(
                            dst.host.as_str(),
                            "smtp-mail.outlook.com" | "smtp.office365.com"
                        )
                        && upgrade,
                    "微软令牌只能用于官方邮件服务器和加密端口"
                );
            }
            Auth::Google => {
                self.tenant.clear();
                ensure!(
                    self.client_id.ends_with(".apps.googleusercontent.com")
                        && safe(&self.client_id),
                    "请选择 Google 桌面应用 OAuth JSON"
                );
                let input = if self.receive == Receive::Imap {
                    "imap.gmail.com"
                } else {
                    "pop.gmail.com"
                };
                ensure!(
                    implicit
                        && src.host == input
                        && dst.host == "smtp.gmail.com"
                        && (upgrade || (dst.tls == Tls::Implicit && dst.port == 465)),
                    "Google 令牌只能用于官方邮件服务器和加密端口"
                );
            }
            Auth::Password => bail!("授权方式错误"),
        }
        Ok(())
    }
    pub(crate) fn source(&self) -> String {
        format!(
            "{:x}",
            Sha256::digest(format!(
                "{}\0{}\0{}\0{}",
                self.receive.name(),
                self.incoming.host,
                self.incoming.port,
                self.incoming.login
            ))
        )
    }
    pub(crate) fn key(&self, address: &str) -> Result<String> {
        Ok(format!(
            "mail:{:x}",
            Sha256::digest(serde_json::to_vec(&(
                address,
                self.receive,
                &self.incoming,
                &self.outgoing,
                self.auth,
                &self.client_id,
                &self.tenant,
                self.separate_password
            ))?)
        ))
    }
}
pub(crate) fn is_guid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
