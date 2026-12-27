//! Exercise the application authorization code in an isolated integration
//! crate. Only the browser, provider HTTP responses, vault and final mail
//! login are test doubles. The callback uses a real ephemeral TCP socket.
//! The separate TLS suite covers the actual SASL logins and vault key scoping.
use anyhow::{Result, ensure};
use mailgull::{
    mail::{Auth, Config, Provider, Receive},
    mime, model,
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
    exchanges: usize,
    renewals: usize,
    checks: usize,
}
thread_local! {static DEMO:RefCell<Session>=RefCell::new(Session::default());}
fn session<T>(f: impl FnOnce(&mut Session) -> T) -> T {
    DEMO.with_borrow_mut(f)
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
    use sha2::{Digest, Sha256};
    use std::{
        io::{BufRead, BufReader, Write},
        net::{Ipv4Addr, TcpStream},
        time::Duration,
    };
    use url::{Url, form_urlencoded};
    pub fn put_secret(key: &str, value: &str) -> Result<()> {
        session(|s| {
            s.vault.insert(key.into(), value.into());
        });
        Ok(())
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
                assert_eq!(args["scope"], "https://mail.google.com/");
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
                    assert_eq!(args["client_secret"], PRIVATE);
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
                    assert_eq!(args["refresh_token"], REFRESH);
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
    let file = dir.join("mock.json");
    let mut cfg = provider.config(&address, kind);
    if provider == Provider::Google {
        std::fs::write(
            &file,
            serde_json::to_vec(
                &serde_json::json!({"installed":{"client_id":GOOGLE_ID,"client_secret":PRIVATE}}),
            )?,
        )?;
    } else {
        cfg.client_id = MS_ID.into();
    }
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
            credentials::Credential::Google(file.clone())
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
