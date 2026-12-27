//! Real loopback TCP/TLS peers with a test-only issuer. No machine trust
//! settings, accounts, private mailbox data or production passwords are used.
use super::*;
use crate::{
    model::*,
    outbox,
    search::{Index, Sort},
    store::Store,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rustls::{
    ClientConfig, RootCertStore, ServerConfig, ServerConnection, StreamOwned,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    process::Command,
    sync::OnceLock,
    thread,
    time::Duration,
};

const USER: &str = "member@example.test";
const PASSWORD: &str = "synthetic-code";
const TOKEN: &str = "simulated-token";
struct Issuer {
    client: Arc<ClientConfig>,
    server: Arc<ServerConfig>,
}
fn certs() -> &'static Issuer {
    static ISSUER: OnceLock<Issuer> = OnceLock::new();
    ISSUER.get_or_init(||{
        let work=std::env::temp_dir().join(format!("mailgull-test-{}",unique()));
        crate::store::private_dir(&work).unwrap();
        let openssl=|s:&str|{
            let res=Command::new("/usr/bin/openssl").args(s.split_whitespace()).current_dir(&work).output().unwrap();
            assert!(res.status.success(),"{}",String::from_utf8_lossy(&res.stderr));
        };
        fs::write(work.join("ext.cnf"),"[req]\ndistinguished_name = dn\n[dn]\n[ca]\nbasicConstraints = critical,CA:TRUE\nkeyUsage = critical,keyCertSign,cRLSign\n[peer]\nbasicConstraints = critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1,DNS:localhost\n").unwrap();
        openssl("req -new -x509 -newkey rsa:2048 -nodes -subj /CN=MailGull-Local-Fixture -days 1 -config ext.cnf -extensions ca -keyout root.key -out root.pem");
        openssl("req -new -newkey rsa:2048 -nodes -subj /CN=localhost -keyout test.key -out test.csr");
        openssl("x509 -req -in test.csr -CA root.pem -CAkey root.key -CAcreateserial -days 1 -sha256 -extfile ext.cnf -extensions peer -out server.pem");
        let root=CertificateDer::from_pem_file(work.join("root.pem")).unwrap();
        let server=CertificateDer::from_pem_file(work.join("server.pem")).unwrap();
        let key=PrivateKeyDer::from_pem_file(work.join("test.key")).unwrap();
        fs::remove_dir_all(work).unwrap();
        let mut store=RootCertStore::empty();
        store.add(root).unwrap();
        let crypto=Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let c=ClientConfig::builder_with_provider(crypto.clone()).with_safe_default_protocol_versions().unwrap().with_root_certificates(store).with_no_client_auth();
        let s=ServerConfig::builder_with_provider(crypto).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![server],key).unwrap();
        Issuer{client:Arc::new(c),server:Arc::new(s)}
    })
}
trait Io: Read + Write {}
impl<T: Read + Write> Io for T {}
struct Peer(BufReader<Box<dyn Io>>);
impl Peer {
    fn tls(s: TcpStream) -> Self {
        let server = ServerConnection::new(certs().server.clone()).unwrap();
        Self(BufReader::new(Box::new(StreamOwned::new(server, s))))
    }
    fn start(mut s: TcpStream, proto: &str) -> Self {
        let mut plain = Peer(BufReader::new(Box::new(s.try_clone().unwrap())));
        match proto {
            "pop" => {
                plain.say("+OK POP3");
                plain.expect("STLS");
                plain.say("+OK upgrade");
            }
            "imap" => {
                plain.say("* OK IMAP");
                plain.expect("M0 STARTTLS");
                plain.say("M0 OK start");
            }
            "smtp" => {
                plain.say("220 test");
                plain.expect("EHLO [127.0.0.1]");
                plain.say("250-server\r\n250-STARTTLS\r\n250 AUTH LOGIN");
                plain.expect("STARTTLS");
                plain.say("220 upgrade");
            }
            _ => panic!("unknown protocol"),
        }
        drop(plain);
        s.flush().unwrap();
        Self::tls(s)
    }
    fn line(&mut self) -> String {
        let mut s = String::new();
        self.0.read_line(&mut s).unwrap();
        assert!(s.ends_with("\r\n"), "missing line {s:?}");
        s.truncate(s.len() - 2);
        s
    }
    fn expect(&mut self, expected: &str) {
        assert_eq!(self.line(), expected)
    }
    fn raw(&mut self, data: &[u8]) {
        self.0.get_mut().write_all(data).unwrap();
        self.0.get_mut().flush().unwrap();
    }
    fn say(&mut self, line: &str) {
        self.raw(format!("{line}\r\n").as_bytes());
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        let mut data = vec![0; n];
        self.0.read_exact(&mut data).unwrap();
        data
    }
    fn imap(&mut self, expected: &str, reply: &str) {
        let line = self.line();
        let (tag, sent) = line.split_once(' ').unwrap();
        assert_eq!(sent, expected);
        if !reply.is_empty() {
            self.say(reply);
        }
        self.say(&format!("{tag} OK done"));
    }
    fn login_imap(&mut self, starttls: bool) {
        if !starttls {
            self.say("* OK IMAP4rev1")
        }
        self.imap("CAPABILITY", "* CAPABILITY IMAP4rev1 AUTH=PLAIN SASL-IR");
        self.imap(
            &format!(
                "AUTHENTICATE PLAIN {}",
                STANDARD.encode(format!("\0{USER}\0{PASSWORD}"))
            ),
            "",
        );
        self.imap(
            "CAPABILITY",
            "* CAPABILITY IMAP4rev1 CONDSTORE MOVE UIDPLUS",
        );
    }
    fn login_smtp(&mut self, starttls: bool, secret: &str) {
        if !starttls {
            self.say("220 SMTP")
        }
        self.expect("EHLO [127.0.0.1]");
        self.say("250-test\r\n250-SIZE 64000000\r\n250-AUTH PLAIN\r\n250 8BITMIME");
        self.expect(&format!(
            "AUTH PLAIN {}",
            STANDARD.encode(format!("\0{USER}\0{secret}"))
        ));
        self.say("235 accepted");
    }
    fn login_pop(&mut self, starttls: bool) {
        if !starttls {
            self.say("+OK POP3");
        }
        self.expect(&format!("USER {USER}"));
        self.say("+OK");
        self.expect(&format!("PASS {PASSWORD}"));
        self.say("+OK");
    }
}
fn fixture(
    n: usize,
    mut script: impl FnMut(usize, TcpStream) + Send + 'static,
) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        for i in 0..n {
            let (s, addr) = listener.accept().unwrap();
            assert!(addr.ip().is_loopback());
            s.set_nodelay(true).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            s.set_write_timeout(Some(Duration::from_secs(10))).unwrap();
            script(i, s);
        }
    });
    (port, handle)
}
fn config(proto: Receive, recv: u16, send: u16) -> Config {
    let mut config = Provider::Custom.config(USER, proto);
    config.incoming.host = "127.0.0.1".into();
    config.incoming.port = recv;
    config.outgoing.host = "127.0.0.1".into();
    config.outgoing.port = send;
    config.append_sent = false;
    config
}
fn client(c: &Config) -> Client {
    Client {
        account: USER.into(),
        cfg: c.clone(),
        user_secret: PASSWORD.into(),
        smtp_secret: "synthetic-out".into(),
        tls: certs().client.clone(),
    }
}
fn mailbox(cfg: &Config) -> (Store, Settings) {
    let db = Store::memory().unwrap();
    let mut s = Settings::with_account(USER);
    s.mail = Some(cfg.clone());
    db.save_settings(&s).unwrap();
    (db, s)
}
fn mail(id: usize) -> String {
    format!(
        "From: Team <team@example.test>\r\nTo: {USER}\r\nSubject: Reports {id}\r\nMessage-ID: <m{id}@example.test>\r\nDate: Tue, 23 Jun 2026 10:00:00 +0800\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n本月电子发票 {id}\r\n.line test\r\n"
    )
}
fn template() -> Draft {
    Draft {
        to: "a@example.test".into(),
        cc: "c@example.test".into(),
        bcc: "b@example.test".into(),
        subject: "周会准备".into(),
        body: "测试\n.\n..begin\nend".into(),
        ..Draft::blank()
    }
}
fn task(db: &Store, s: &Settings, config: &Config) -> Result<Option<String>> {
    Delivery::default().process(db, s, true, || Ok(client(config)))
}

#[test]
fn provider_presets_and_restricted_oauth() {
    for (domain, p, incoming, outgoing, port) in [
        ("qq.com", Provider::Qq, "imap.qq.com", "smtp.qq.com", 465),
        (
            "vip.qq.com",
            Provider::Qq,
            "imap.qq.com",
            "smtp.qq.com",
            465,
        ),
        (
            "yeah.net",
            Provider::Yeah,
            "imap.yeah.net",
            "smtp.yeah.net",
            465,
        ),
        (
            "aliyun.com",
            Provider::Alibaba,
            "imap.aliyun.com",
            "smtp.aliyun.com",
            465,
        ),
        (
            "hotmail.com",
            Provider::Outlook,
            "outlook.office365.com",
            "smtp-mail.outlook.com",
            587,
        ),
        (
            "me.com",
            Provider::Icloud,
            "imap.mail.me.com",
            "smtp.mail.me.com",
            587,
        ),
        (
            "foxmail.com",
            Provider::Qq,
            "imap.qq.com",
            "smtp.qq.com",
            465,
        ),
        (
            "163.com",
            Provider::N163,
            "imap.163.com",
            "smtp.163.com",
            465,
        ),
        (
            "126.com",
            Provider::N126,
            "imap.126.com",
            "smtp.126.com",
            465,
        ),
        (
            "outlook.com",
            Provider::Outlook,
            "outlook.office365.com",
            "smtp-mail.outlook.com",
            587,
        ),
        (
            "icloud.com",
            Provider::Icloud,
            "imap.mail.me.com",
            "smtp.mail.me.com",
            587,
        ),
        (
            "example.test",
            Provider::Custom,
            "imap.example.test",
            "smtp.example.test",
            465,
        ),
        (
            "gmail.com",
            Provider::Google,
            "imap.gmail.com",
            "smtp.gmail.com",
            465,
        ),
        (
            "exmail.qq.com",
            Provider::Tencent,
            "imap.exmail.qq.com",
            "smtp.exmail.qq.com",
            465,
        ),
        (
            "qiye.163.com",
            Provider::Netease,
            "imap.qiye.163.com",
            "smtp.qiye.163.com",
            994,
        ),
        (
            "qiye.aliyun.com",
            Provider::Alibaba,
            "imap.qiye.aliyun.com",
            "smtp.qiye.aliyun.com",
            465,
        ),
        (
            "org.onmicrosoft.com",
            Provider::Microsoft365,
            "outlook.office365.com",
            "smtp.office365.com",
            587,
        ),
    ] {
        let addr = format!("user@{domain}");
        assert_eq!(Provider::detect(&addr), p);
        let mut cfg = p.config(&addr, Receive::Imap);
        assert_eq!(cfg.incoming.host, incoming);
        assert_eq!(cfg.outgoing.host, outgoing);
        assert_eq!(cfg.outgoing.port, port);
        let mut pop = p.config(&addr, Receive::Pop3);
        if p == Provider::Icloud {
            assert_eq!(pop.receive, Receive::Imap);
            assert_eq!(cfg.incoming.login, "user");
        } else {
            assert_eq!(pop.incoming.port, 995);
            let expected = if domain == "aliyun.com" {
                "pop3.aliyun.com".to_string()
            } else {
                incoming.replacen("imap.", "pop.", 1)
            };
            assert_eq!(pop.incoming.host, expected);
        }
        for v in [&mut cfg, &mut pop] {
            if v.auth == Auth::Microsoft {
                v.client_id = "11111111-2222-3333-4444-555555555555".into();
            }
            if v.auth == Auth::Google {
                v.client_id = "client.apps.googleusercontent.com".into();
            }
            v.normalize(&addr).unwrap();
            if v.auth != Auth::Password {
                let mut evil = v.clone();
                evil.incoming.host = "example.test".into();
                assert!(evil.normalize(&addr).is_err());
                let mut evil = v.clone();
                evil.outgoing.host = "smtp.invalid".into();
                assert!(evil.normalize(&addr).is_err());
                let mut evil = v.clone();
                evil.outgoing.port = 123;
                assert!(evil.normalize(&addr).is_err());
            }
        }
    }
    for item in [
        "mail.test:443",
        "user@host",
        "https://bad",
        "host/a",
        "host\r\n",
        "a..b",
    ] {
        let mut cfg = config(Receive::Imap, 993, 465);
        cfg.incoming.host = item.replace("\r\n", "\r\nAUTH");
        assert!(cfg.normalize(USER).is_err(), "{item}");
    }
    let mut c = config(Receive::Imap, 993, 465);
    let key = c.key(USER).unwrap();
    c.outgoing.host = "other.example.test".into();
    assert_ne!(key, c.key(USER).unwrap());
    assert_ne!(key, c.key("another@example.test").unwrap());
    assert!(Client::new(USER, c.clone(), "token\r\nCMD".into(), String::new()).is_err());
}
#[test]
fn encrypted_probe_uses_separate_smtp_login_and_never_issues_mail() -> Result<()> {
    let (recv, a) = fixture(1, |_, s| {
        let mut p = Peer::start(s, "imap");
        p.login_imap(true);
        p.imap(
            "EXAMINE \"INBOX\" (CONDSTORE)",
            "* 0 EXISTS\r\n* OK [UIDVALIDITY 9]",
        );
        assert!(p.line().ends_with(" LOGOUT"));
    });
    let (send, b) = fixture(1, |_, s| {
        let mut p = Peer::start(s, "smtp");
        p.login_smtp(true, "synthetic-out");
        p.expect("QUIT");
    });
    let mut cfg = config(Receive::Imap, recv, send);
    cfg.incoming.tls = Tls::StartTls;
    cfg.outgoing.tls = Tls::StartTls;
    cfg.separate_password = true;
    client(&cfg).check()?;
    a.join().unwrap();
    b.join().unwrap();
    Ok(())
}
#[test]
fn reject_untrusted_cert_and_plaintext_credentials() -> Result<()> {
    let (port, h) = fixture(1, |_, stream| {
        let mut p = Peer::tls(stream);
        let _ = p.0.read(&mut [0; 1]);
    });
    let mut c = client(&config(Receive::Imap, port, port));
    c.tls = wire::tls_config()?;
    let res = imap::Imap::login(&c.login(false));
    assert!(res.is_err());
    h.join().unwrap();
    let (port, h) = fixture(3, |i, s| {
        let mut p = Peer(BufReader::new(Box::new(s)));
        match i {
            0 => {
                p.say("220 SMTP");
                p.expect("EHLO [127.0.0.1]");
                p.say("250 AUTH PLAIN LOGIN");
            }
            1 => {
                p.say("* OK");
                p.expect("M0 STARTTLS");
                p.say("M0 NO cleartext only");
            }
            _ => {
                p.say("+OK");
                p.expect("STLS");
                p.say("-ERR no");
            }
        }
        let mut remaining = Vec::new();
        p.0.read_to_end(&mut remaining).unwrap();
        assert!(remaining.is_empty());
    });
    let mut cfg = config(Receive::Imap, port, port);
    cfg.incoming.tls = Tls::StartTls;
    cfg.outgoing.tls = Tls::StartTls;
    let c = client(&cfg);
    assert!(smtp::Smtp::login(&c.login(true)).is_err());
    assert!(imap::Imap::login(&c.login(false)).is_err());
    assert!(pop::Pop::login(&c.login(false)).is_err());
    h.join().unwrap();
    Ok(())
}

mod transport;

mod imap_cases;

#[test]
fn migration_from_v6_preserves_gmail_cache_and_blocks_binding_collision() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("mailgull-migrate-{}", unique()));
    let path = dir.join("old.sqlite");
    let id;
    let draft = template();
    {
        let db = Store::open(&path)?;
        let mut s = Settings::with_account(USER);
        s.oauth_client_id = "fixture.apps.googleusercontent.com".into();
        s.signature = "原签名".into();
        let mut legacy = serde_json::to_value(&s)?;
        legacy.as_object_mut().unwrap().remove("mail");
        db.set("settings", &legacy.to_string())?;
        db.set("history_id", "805")?;
        let mut m = crate::mime::parse(mail(1).as_bytes())?;
        m.uid = "1234".into();
        m.labels = vec!["INBOX".into(), "UNREAD".into()];
        id = db.upsert(&m)?;
        db.modify(&[id], &Delta::new(&["STARRED"], &[]), true)?;
        db.save_draft(&draft)?;
        db.conn.execute_batch("DROP TABLE imap_items;DROP TABLE imap_boxes;DROP TABLE incoming_rules;PRAGMA user_version=6;")?;
    }
    {
        let db = Store::open(&path)?;
        assert_eq!(db.ids("PRAGMA user_version", [])?, [7]);
        assert_eq!(
            db.ids(
                "SELECT count(*) FROM imap_boxes JOIN imap_items JOIN incoming_rules",
                []
            )?,
            [0]
        );
        let s = db.settings()?;
        assert!(s.mail.is_none());
        assert_eq!(
            (s.signature.as_str(), s.oauth_client_id.as_str()),
            ("原签名", "fixture.apps.googleusercontent.com")
        );
        assert_eq!(db.get("history_id")?.as_deref(), Some("805"));
        assert_eq!(db.drafts()?[0].id, draft.id);
        assert_eq!(
            db.ids(
                "SELECT count(*) FROM work WHERE kind='labels' AND uid='1234'",
                []
            )?,
            [1]
        );
        assert_eq!(
            Index::load(&db)?.matching_ids(&db, "in:inbox is:unread is:starred 发票")?,
            [id]
        );
        assert!(credentials::check_binding(&db, USER, &config(Receive::Imap, 993, 465)).is_err());
        db.integrity()?;
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn server_changes_require_a_clean_queue_and_rebind_credentials() -> Result<()> {
    let mut c = config(Receive::Imap, 993, 465);
    c.normalize(USER)?;
    let (db, _) = mailbox(&c);
    let mut next = c.clone();
    next.incoming.login = "another".into();
    assert_ne!(c.key(USER)?, next.key(USER)?);
    assert_ne!(c.source(), next.source());
    let old = credentials::check_binding(&db, USER, &next)?;
    assert_eq!(old, Some(c.key(USER)?));
    db.enqueue("send", "queued", now() + 500, "{}")?;
    assert!(credentials::check_binding(&db, USER, &next).is_err());
    assert_eq!(credentials::check_binding(&db, USER, &c)?, old);
    assert!(credentials::check_binding(&db, "other@example.test", &c).is_err());
    Ok(())
}

#[test]
fn oauth_permissions_and_token_endpoints_are_scoped() {
    for (kind, grant, excluded) in [
        (
            Receive::Imap,
            "IMAP.AccessAsUser.All",
            "POP.AccessAsUser.All",
        ),
        (
            Receive::Pop3,
            "POP.AccessAsUser.All",
            "IMAP.AccessAsUser.All",
        ),
    ] {
        let mut cfg = Provider::Microsoft365.config(USER, kind);
        cfg.client_id = "12345678-2222-3333-4444-555555555555".into();
        cfg.normalize(USER).unwrap();
        let scope = credentials::scopes(&cfg);
        assert!(
            scope.contains(grant)
                && scope.contains("SMTP.Send")
                && scope.contains("offline_access")
        );
        assert!(!scope.contains(excluded));
        cfg.tenant = "untrusted.example.test".into();
        assert!(cfg.normalize(USER).is_err());
        cfg.auth = Auth::Password;
        assert!(cfg.normalize(USER).is_err());
        assert_eq!(
            credentials::scopes(&Provider::Google.config(USER, kind)),
            "https://mail.google.com/"
        );
    }
    let endpoint = "https://login.microsoftonline.com/common/oauth2/v2.0/token";
    let mime = "application/x-www-form-urlencoded";
    for (method, url, key, content) in [
        ("GET", endpoint, "", mime),
        ("POST", endpoint, "unrelated", mime),
        ("POST", endpoint, "", "application/json"),
        (
            "POST",
            "http://login.microsoftonline.com/common/oauth2/v2.0/token",
            "",
            mime,
        ),
        (
            "POST",
            "https://login.microsoftonline.com/other/oauth2/v2.0/token",
            "",
            mime,
        ),
        (
            "POST",
            "https://login.microsoftonline.com/common/oauth2/v2.0/token?query=q",
            "",
            mime,
        ),
        (
            "POST",
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            "",
            mime,
        ),
    ] {
        let error = crate::native::request(method, url, key, content, &[], None)
            .err()
            .unwrap();
        assert!(error.to_string().contains("本机地址") || error.to_string().contains("HTTPS 接口"));
    }
}
