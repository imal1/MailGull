//! Exercise the application authorization code in an isolated integration
//! crate. Only the browser, provider HTTP responses, vault and final mail
//! login are test doubles. The callback uses a real ephemeral TCP socket.
//! The separate TLS suite covers the actual SASL logins and vault key scoping.
use anyhow::{Result, ensure};
use mailgull::{
    mail::{Auth, Config, Provider, Receive},
    model,
};
use std::{cell::RefCell, collections::BTreeMap, path::PathBuf};
const MS_ID: &str = "12345678-2222-3333-4444-555555555555";
const GOOGLE_ID: &str = "mock.apps.googleusercontent.com";
const PRIVATE: &str = "synthetic-desktop-key";
const TOKEN: &str = "synthetic-authenticated-session";
const RENEWED: &str = "synthetic-renewed-session";
const REFRESH: &str = "synthetic-original-refresh";
const ROTATED: &str = "synthetic-rotated-refresh";

#[derive(Default)]
struct Session {
    dir: PathBuf,
    provider: Option<Provider>,
    kind: Option<Receive>,
    address: String,
    vault: BTreeMap<String, String>,
    callback: Option<std::thread::JoinHandle<()>>,
    challenge: String,
    redirect: String,
    scope: String,
    denied: bool,
    no_refresh: bool,
    reject_login: bool,
    gmail: bool,
    profile: Option<String>,
    responses: std::collections::VecDeque<i32>,
    reject_grant: bool,
    legacy_google: bool,
    reject_vault_write: bool,
    exchanges: usize,
    renewals: usize,
    checks: usize,
}
thread_local! {static SESSION:RefCell<Session>=RefCell::new(Session::default());}
fn session<T>(f: impl FnOnce(&mut Session) -> T) -> T {
    SESSION.with_borrow_mut(f)
}

mod mime {
    pub use mailgull::mime::{draft_rfc822, parse, validate_address};
    // The adapter only tests HTTP exchanges, never the private MIME size limit.
    pub const MAIL_LIMIT: usize = 64 << 20;
}

mod store {
    pub use mailgull::store::Store;
    pub fn account_path(address: &str) -> std::path::PathBuf {
        super::session(|s| {
            assert_eq!(address, s.address);
            s.dir.join("synthetic.sqlite")
        })
    }
}

mod mail {
    pub fn tenant_valid(tenant: &str) -> bool {
        matches!(tenant, "common" | "organizations")
    }
}
// The vault is scoped to one synthetic account per test, with no access to
// any system credential. Production key derivation is crate-private.
trait TestKey {
    fn key(&self, address: &str) -> Result<String>;
}
impl TestKey for Config {
    fn key(&self, address: &str) -> Result<String> {
        Ok(format!("{address}/{:?}/{:?}", self.auth, self.receive))
    }
}

struct Client {
    secret: String,
}
impl Client {
    fn new(address: &str, cfg: Config, secret: String, smtp: String) -> Result<Self> {
        session(|s| {
            assert_eq!(address, s.address);
            assert_eq!(cfg.receive, s.kind.unwrap());
            assert_eq!(cfg.provider, s.provider.unwrap());
            assert!(!cfg.separate_password && smtp.is_empty());
            assert!(secret == TOKEN || secret == RENEWED);
        });
        Ok(Self { secret })
    }
    fn check(&self) -> Result<()> {
        session(|s| {
            s.checks += 1;
            ensure!(!s.reject_login, "synthetic SMTP login rejected");
            Ok(())
        })
    }
}

#[allow(dead_code)]
#[path = "../src/oauth.rs"]
mod desktop_flow;
#[allow(dead_code)]
#[path = "../src/gmail.rs"]
mod gmail;
use desktop_flow as oauth;
#[allow(dead_code)]
mod credentials {
    use super::TestKey;
    include!("../src/mail/credentials.rs");
}

mod native {
    use super::*;
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use mailgull::native::Response;
    pub use mailgull::native::TransportFailure;
    use sha2::{Digest, Sha256};
    use std::{
        io::{BufRead, BufReader, Write},
        net::{Ipv4Addr, TcpStream},
        time::Duration,
    };
    use url::{Url, form_urlencoded};
    pub fn put_secret(key: &str, value: &str) -> Result<()> {
        session(|s| {
            ensure!(!s.reject_vault_write, "synthetic keychain unavailable");
            s.vault.insert(key.into(), value.into());
            Ok(())
        })
    }
    pub fn secret(key: &str) -> Result<Option<String>> {
        Ok(session(|s| s.vault.get(key).cloned()))
    }
    pub fn delete_secret(key: &str) -> Result<()> {
        session(|s| s.vault.remove(key));
        Ok(())
    }
    pub fn open_https(url: &str) -> Result<()> {
        let u = Url::parse(url)?;
        let args = u.query_pairs().into_owned().collect::<BTreeMap<_, _>>();
        let callback = Url::parse(&args["redirect_uri"])?;
        ensure!(u.scheme() == "https" && callback.scheme() == "http" && callback.path() == "/");
        let port = callback.port().unwrap();
        ensure!(port != 0);
        session(|s| {
            let google = s.provider == Some(Provider::Google);
            if google {
                assert_eq!(u.host_str(), Some("accounts.google.com"));
                assert_eq!(u.path(), "/o/oauth2/v2/auth");
                assert_eq!(callback.host_str(), Some("127.0.0.1"));
                assert_eq!(args["client_id"], GOOGLE_ID);
                assert_eq!(args["access_type"], "offline");
                assert_eq!(
                    args["scope"],
                    if s.gmail {
                        "https://www.googleapis.com/auth/gmail.modify https://www.googleapis.com/auth/gmail.settings.basic"
                    } else {
                        "https://mail.google.com/"
                    }
                );
            } else {
                assert_eq!(u.host_str(), Some("login.microsoftonline.com"));
                let tenant = if s.provider == Some(Provider::Outlook) {
                    "common"
                } else {
                    "organizations"
                };
                assert_eq!(u.path(), format!("/{tenant}/oauth2/v2.0/authorize"));
                assert_eq!(callback.host_str(), Some("localhost"));
                assert_eq!(args["login_hint"], s.address);
                assert_eq!(args["client_id"], MS_ID);
                let method = if s.kind == Some(Receive::Imap) {
                    "IMAP"
                } else {
                    "POP"
                };
                assert_eq!(
                    args["scope"],
                    format!(
                        "offline_access https://outlook.office.com/{method}.AccessAsUser.All https://outlook.office.com/SMTP.Send"
                    )
                );
            }
            assert_eq!(args["response_type"], "code");
            assert_eq!(args["code_challenge_method"], "S256");
            assert_ne!(s.challenge, args["code_challenge"]);
            assert!(!args.contains_key("client_secret") && !args.contains_key("code_verifier"));
            s.scope = args["scope"].clone();
            s.challenge = args["code_challenge"].clone();
            s.redirect = args["redirect_uri"].clone();
            let csrf = args["state"].clone();
            assert!(!csrf.is_empty());
            let denied = s.denied;
            assert!(s.callback.is_none());
            s.callback = Some(std::thread::spawn(move || {
                let send = |query: &str, status: &str| {
                    let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
                    client
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    write!(client, "GET /?{query} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
                    let mut response = String::new();
                    BufReader::new(client).read_line(&mut response).unwrap();
                    assert!(response.starts_with(status));
                };
                TcpStream::connect((Ipv4Addr::LOCALHOST, port))
                    .unwrap()
                    .write_all(b"\xff\n")
                    .unwrap();
                send("code=unexpected&state=incorrect", "HTTP/1.1 400");
                if denied {
                    send(&format!("state={csrf}&error=access_denied"), "HTTP/1.1 400");
                } else {
                    send(
                        &format!("state={csrf}&code=offline%2Btest%2Fcode"),
                        "HTTP/1.1 200",
                    );
                }
            }));
        });
        Ok(())
    }
    pub fn request(
        method: &str,
        url: &str,
        key: &str,
        content: &str,
        bytes: &[u8],
        _: Option<()>,
    ) -> Result<Response> {
        if let Some(path) = url.strip_prefix("https://gmail.googleapis.com/gmail/v1/users/me/") {
            return session(|s| {
                assert!(s.gmail);
                if path == "profile" {
                    assert_eq!((method, key, content), ("GET", TOKEN, ""));
                    assert!(bytes.is_empty());
                    return Ok(Response {
                        status: 200,
                        bytes: serde_json::to_vec(&serde_json::json!({"emailAddress":s.profile}))?,
                    });
                }
                assert_eq!(key, RENEWED);
                assert_eq!(content, "application/json");
                match (method, path) {
                    ("GET", "labels") => assert!(bytes.is_empty()),
                    ("POST", "messages/send") => assert_eq!(bytes, br#"{"raw":"packet"}"#),
                    ("DELETE", "settings/filters/id") => assert!(bytes.is_empty()),
                    _ => panic!("unexpected Gmail request"),
                }
                let status = s.responses.pop_front().expect("unexpected retry");
                let bytes = match status {
                    200 => br#"{"labels":[]}"#.to_vec(),
                    204 => vec![],
                    _ => b"server failure".to_vec(),
                };
                Ok(Response { status, bytes })
            });
        }
        if session(|s| s.reject_grant) {
            return Ok(Response {
                status: 403,
                bytes: vec![],
            });
        }
        assert_eq!(
            (method, key, content),
            ("POST", "", "application/x-www-form-urlencoded")
        );
        let args = form_urlencoded::parse(bytes)
            .into_owned()
            .collect::<BTreeMap<_, _>>();
        let data = session(|s| {
            match s.provider.unwrap() {
                Provider::Google => {
                    assert_eq!(url, "https://oauth2.googleapis.com/token");
                    assert_eq!(args["client_id"], GOOGLE_ID);
                    if s.legacy_google {
                        assert_eq!(args["grant_type"], "refresh_token");
                        assert_eq!(args["client_secret"], PRIVATE);
                    } else {
                        assert!(!args.contains_key("client_secret"));
                    }
                }
                v => {
                    let t = if v == Provider::Outlook {
                        "common"
                    } else {
                        "organizations"
                    };
                    assert_eq!(
                        url,
                        format!("https://login.microsoftonline.com/{t}/oauth2/v2.0/token")
                    );
                    assert_eq!(args["client_id"], MS_ID);
                    assert_eq!(args["scope"], s.scope);
                    assert!(!args.contains_key("client_secret"));
                }
            }
            match args["grant_type"].as_str() {
                "authorization_code" => {
                    s.exchanges += 1;
                    assert_eq!(args["code"], "offline+test/code");
                    assert_eq!(args["redirect_uri"], s.redirect);
                    let verifier = &args["code_verifier"];
                    assert!((43..=128).contains(&verifier.len()));
                    assert_eq!(
                        s.challenge,
                        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
                    );
                    serde_json::json!({"access_token":TOKEN,"expires_in":0,"refresh_token":if s.no_refresh{""}else{REFRESH}})
                }
                "refresh_token" => {
                    s.renewals += 1;
                    assert_eq!(
                        args["refresh_token"],
                        if s.gmail && s.renewals > 1 && !s.legacy_google {
                            ROTATED
                        } else {
                            REFRESH
                        }
                    );
                    serde_json::json!({"access_token":RENEWED,"expires_in":3600,"refresh_token":ROTATED})
                }
                _ => panic!("unexpected OAuth grant"),
            }
        });
        Ok(Response {
            status: 200,
            bytes: serde_json::to_vec(&data)?,
        })
    }
}

fn exercise(provider: Provider, kind: Receive) -> Result<()> {
    let dir = std::env::temp_dir().join(format!("mailgull-oauth-{}", model::unique()));
    mailgull::store::private_dir(&dir)?;
    let address = format!("{}@example.test", model::unique());
    let mut cfg = provider.config(&address, kind);
    cfg.client_id = if provider == Provider::Google {
        GOOGLE_ID
    } else {
        MS_ID
    }
    .into();
    session(|s| {
        *s = Session {
            provider: Some(provider),
            kind: Some(kind),
            dir: dir.clone(),
            address: address.clone(),
            ..Default::default()
        }
    });
    let dbpath = store::account_path(&address);
    let connect = |save| {
        let credential = if provider == Provider::Google {
            credentials::Credential::Google
        } else {
            credentials::Credential::Microsoft
        };
        let result = credentials::connect(&address, cfg.clone(), credential, save);
        session(|s| s.callback.take().unwrap().join().unwrap());
        result
    };
    session(|s| s.denied = true);
    assert!(connect(true).is_err());
    assert_eq!(session(|s| s.exchanges), 0);
    session(|s| {
        s.denied = false;
        s.no_refresh = true;
    });
    assert!(connect(true).is_err());
    session(|s| {
        s.no_refresh = false;
        s.reject_login = true;
    });
    assert!(connect(true).is_err());
    session(|s| s.reject_login = false);
    connect(false)?;
    assert!(session(|s| s.vault.is_empty()) && !dbpath.exists());
    connect(true)?;
    let settings = store::Store::open(&dbpath)?.settings()?;
    let c = settings.mail.as_ref().unwrap();
    assert_eq!(session(|s| s.exchanges), 4);
    assert_eq!(session(|s| s.checks), 3);
    assert_eq!(credentials::load(&address, c)?.secret, RENEWED);
    credentials::test_saved(&settings)?;
    assert_eq!(session(|s| s.renewals), 1);
    let stored = native::secret(&c.key(&address)?)?.unwrap();
    assert!(stored.contains(ROTATED) && !stored.contains(REFRESH) && !stored.contains(RENEWED));
    credentials::disconnect(&settings)?;
    assert!(credentials::load(&address, c).is_err() && session(|s| s.vault.is_empty()));
    let bytes = std::fs::read(&dbpath)?;
    for secret in [TOKEN, REFRESH, ROTATED, RENEWED, PRIVATE] {
        assert!(!bytes.windows(secret.len()).any(|s| s == secret.as_bytes()));
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn microsoft_personal_and_enterprise_grants_refresh_rotation_and_logout() -> Result<()> {
    for provider in [Provider::Outlook, Provider::Microsoft365] {
        for protocol in [Receive::Imap, Receive::Pop3] {
            exercise(provider, protocol)?;
        }
    }
    Ok(())
}
#[test]
fn google_imap_and_pop_permissions_probe_and_refresh() -> Result<()> {
    for protocol in [Receive::Imap, Receive::Pop3] {
        exercise(Provider::Google, protocol)?;
    }
    Ok(())
}

#[test]
fn previous_google_credentials_refresh_without_developer_files() -> Result<()> {
    for gmail in [false, true] {
        let address = format!("{}@example.test", model::unique());
        let mut cfg = Provider::Google.config(&address, Receive::Imap);
        cfg.client_id = GOOGLE_ID.into();
        cfg.normalize(&address)?;
        let (key, stored) = if gmail {
            (
                format!("gmail:{address}"),
                serde_json::json!([PRIVATE, REFRESH]),
            )
        } else {
            (
                cfg.key(&address)?,
                serde_json::json!({"Oauth":{"refresh":REFRESH,"client_secret":PRIVATE}}),
            )
        };
        session(|s| {
            *s = Session {
                address: address.clone(),
                provider: Some(Provider::Google),
                gmail,
                kind: Some(Receive::Imap),
                legacy_google: true,
                vault: BTreeMap::from([(key.clone(), stored.to_string())]),
                reject_vault_write: true,
                ..Default::default()
            }
        });
        let renew = || -> Result<String> {
            if gmail {
                let mut settings = model::Settings::with_account(&address);
                settings.oauth_client_id = GOOGLE_ID.into();
                Ok(oauth::Access::new(&settings).token()?.to_owned())
            } else {
                Ok(credentials::load(&address, &cfg)?.secret)
            }
        };
        assert!(
            renew()
                .unwrap_err()
                .to_string()
                .contains("keychain unavailable")
        );
        assert_eq!(native::secret(&key)?.unwrap(), stored.to_string());
        session(|s| s.reject_vault_write = false);
        assert_eq!(renew()?, RENEWED);
        let next = native::secret(&key)?.unwrap();
        assert!(next.contains(ROTATED) && next.contains(PRIVATE) && !next.contains(REFRESH));
        assert_eq!(session(|s| s.exchanges), 0);
    }
    Ok(())
}

#[test]
fn gmail_callback_binding_rotation_and_safe_retry_policy() -> Result<()> {
    use gmail::Api;
    let dir = std::env::temp_dir().join(format!("mailgull-gmail-{}", model::unique()));
    mailgull::store::private_dir(&dir)?;
    let address = format!("{}@example.test", model::unique());
    session(|s| {
        *s = Session {
            provider: Some(Provider::Google),
            gmail: true,
            address: address.clone(),
            dir: dir.clone(),
            ..Default::default()
        }
    });
    for invalid in [
        "",
        "example.test",
        ".apps.googleusercontent.com",
        "bad/id.apps.googleusercontent.com",
    ] {
        assert!(oauth::authorize(invalid).is_err());
    }
    assert!(oauth::exchange(Some("bad/tenant"), String::new()).is_err());
    let authorize = || {
        let result = oauth::authorize(GOOGLE_ID);
        session(|s| s.callback.take().unwrap().join().unwrap());
        result
    };
    session(|s| s.reject_grant = true);
    assert!(authorize().unwrap_err().to_string().contains("403"));
    session(|s| s.reject_grant = false);
    assert!(authorize().is_err());
    session(|s| s.profile = Some("invalid".into()));
    assert!(authorize().is_err());
    session(|s| {
        s.profile = Some(address.to_uppercase());
        s.no_refresh = true;
    });
    assert!(authorize().is_err());
    assert!(session(|s| s.vault.is_empty()));
    assert!(!store::account_path(&address).exists());
    session(|s| s.no_refresh = false);
    assert_eq!(authorize()?, address);
    let db = store::Store::open(&store::account_path(&address))?;
    let settings = db.settings()?;
    assert_eq!(settings.oauth_client_id, GOOGLE_ID);
    assert_eq!(authorize()?, address);
    db.edit_settings(|s| s.account = "unrelated@example.test".into())?;
    assert!(authorize().is_err());
    db.edit_settings(|s| {
        s.account = address.clone();
        s.mail = Some(Provider::Google.config(&address, Receive::Imap));
    })?;
    assert!(authorize().is_err());
    assert!(db.settings()?.mail.is_some());
    let mut api = oauth::Access::new(&settings);
    api.prepare_send()?;
    assert_eq!(api.token()?, RENEWED);
    assert_eq!(session(|s| s.renewals), 1);
    session(|s| s.responses.extend([401, 429, 200, 503, 204, 401, 401]));
    assert_eq!(api.get("labels")?, serde_json::json!({"labels":[]}));
    assert_eq!(session(|s| s.renewals), 2);
    let stored = native::secret(&format!("gmail:{address}"))?.unwrap();
    assert!(stored.contains(ROTATED) && !stored.contains(REFRESH));
    let send = api.call(
        "POST",
        "messages/send",
        Some(&serde_json::json!({"raw":"packet"})),
    )?;
    assert_eq!(send.code, 503);
    assert!(send.data.is_null());
    assert!(
        api.call("DELETE", "settings/filters/id", None)?
            .require()?
            .is_null()
    );
    assert!(api.get("labels").is_err());
    assert!(session(|s| s.responses.is_empty()));
    native::delete_secret(&format!("gmail:{address}"))?;
    api.expire();
    assert!(api.prepare_send().is_err());
    drop(db);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn failed_settings_transaction_restores_previous_credentials_and_rebinding_removes_old_key()
-> Result<()> {
    let dir = std::env::temp_dir().join(format!("mailgull-rebind-{}", model::unique()));
    mailgull::store::private_dir(&dir)?;
    let address = format!("{}@example.test", model::unique());
    session(|s| {
        *s = Session {
            provider: Some(Provider::Outlook),
            dir: dir.clone(),
            address: address.clone(),
            ..Default::default()
        }
    });
    let db = store::Store::open(&store::account_path(&address))?;
    let connect = |kind| {
        session(|s| s.kind = Some(kind));
        let mut cfg = Provider::Outlook.config(&address, kind);
        cfg.client_id = MS_ID.into();
        let result = credentials::connect(&address, cfg, credentials::Credential::Microsoft, true);
        session(|s| s.callback.take().unwrap().join().unwrap());
        result
    };
    let fail = || {
        db.conn.execute_batch("CREATE TRIGGER reject_save BEFORE INSERT ON kv WHEN NEW.key='settings' BEGIN SELECT RAISE(ABORT,'settings unavailable'); END;")
    };
    fail()?;
    assert!(connect(Receive::Imap).is_err());
    assert!(session(|s| s.vault.is_empty()));
    assert!(db.get("settings")?.is_none());
    db.conn.execute_batch("DROP TRIGGER reject_save")?;
    connect(Receive::Imap)?;
    let old = db.settings()?.mail.unwrap().key(&address)?;
    native::put_secret(&old, "previous-record")?;
    fail()?;
    assert!(connect(Receive::Imap).is_err());
    assert_eq!(native::secret(&old)?.as_deref(), Some("previous-record"));
    db.conn.execute_batch("DROP TRIGGER reject_save")?;
    connect(Receive::Pop3)?;
    assert!(native::secret(&old)?.is_none());
    assert_eq!(db.settings()?.mail.unwrap().receive, Receive::Pop3);
    credentials::disconnect(&db.settings()?)?;
    assert!(session(|s| s.vault.is_empty()));
    drop(db);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
