#!/usr/bin/env python3
"""Run the native QA window against isolated, TLS-only synthetic mailboxes."""
from pathlib import Path
from email import policy
from email.message import EmailMessage
from email.parser import BytesParser
import argparse
import base64
import collections
import json
import os
import plistlib
import shutil
import socketserver
import ssl
import subprocess
import sys
import tempfile
import threading
import traceback


root = Path(__file__).resolve().parents[1]
os.chdir(root)
counts = collections.Counter()
transactions = []
errors = []
state = set()
design = "&mHl27g-/&i76LoQ-"
folders = {"INBOX":625,design:721,"&W6JiN1+AZ2U-":715,"&jd+P2w-":742}
location = ["INBOX",41]
guard = threading.Lock()


def require(value, reason):
    if not value:
        raise RuntimeError(reason)


def issuer(folder):
    (folder/"test.cnf").write_text("""[req]
distinguished_name = dn
[dn]
[ca]
subjectKeyIdentifier=hash
authorityKeyIdentifier=keyid:always
basicConstraints = critical,CA:TRUE
keyUsage = critical,keyCertSign,cRLSign
[peer]
subjectKeyIdentifier=hash
authorityKeyIdentifier=keyid:always
basicConstraints = critical,CA:FALSE
keyUsage=critical,digitalSignature,keyEncipherment
extendedKeyUsage=serverAuth
subjectAltName=IP:127.0.0.1,DNS:localhost
""")

    def openssl(cmd):
        subprocess.run(["/usr/bin/openssl", *cmd.split()], cwd=folder, check=True,
                       stderr=subprocess.PIPE, stdout=subprocess.PIPE)

    openssl("req -new -x509 -newkey rsa:2048 -nodes -subj /CN=MailGull-Test -days 1 -config test.cnf -extensions ca -keyout root.key -out root.pem")
    openssl("req -new -newkey rsa:2048 -nodes -subj /CN=localhost -keyout test.key -out test.csr")
    openssl("x509 -req -in test.csr -CA root.pem -CAkey root.key -CAcreateserial -days 1 -sha256 -extfile test.cnf -extensions peer -out server.pem")
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.minimum_version = ssl.TLSVersion.TLSv1_2
    tls.load_cert_chain(folder/"server.pem", folder/"test.key")
    return tls


def bump(name):
    with guard:
        counts[name] += 1


attachment = b"\x00\x01\xfe\xff\r\n.\r\nMailGull\x00"
file_name = "中文附件.bin"


def sample(name):
    item = EmailMessage(policy=policy.SMTP)
    item["From"] = "reader@example.test"
    item["To"] = name.lower()+"@example.test"
    item["Reply-To"] = "receiver@example.test"
    item["Subject"] = "春季样刊已寄出" if name=="IMAP" else "新一期阅读清单"
    item["Message-ID"] = f"<local-{name.lower()}@example.test>"
    item["Date"] = "Thu, 25 Jun 2026 10:45:00 +0800"
    item.set_content(f"来自 {name} 的本机测试邮件。\n请查收随信附上的资料。")
    item.add_alternative("<p>随信寄出<strong>邮件资料</strong>。</p>",subtype="html")
    item.set_boundary("mailgull-alternatives")
    item.add_attachment(attachment,maintype="application",subtype="octet-stream",filename=file_name)
    item.set_boundary("mailgull-attachments")
    return item


def message(name):
    return sample(name).as_bytes()


def verify_content(parsed, imap):
    text = parsed.get_body(preferencelist=("plain",))
    html = parsed.get_body(preferencelist=("html",))
    require(text and html and "本机回环正文" in text.get_content() and "本机回环正文" in html.get_content(),
            "invalid plain or rich mail body")
    files = list(parsed.iter_attachments())
    if imap:
        require(parsed["In-Reply-To"] and parsed["In-Reply-To"] in parsed["References"],
                "lost reply references")
        require(not files, "unexpected attachment on reply")
    else:
        require(not parsed["In-Reply-To"] and len(files)==1 and files[0].get_filename()==file_name
                and files[0].get_payload(decode=True)==attachment, "forward attachment changed")


def plain(line, user):
    decoded = base64.b64decode(line, validate=True)
    require(decoded == b"\x00"+user.encode()+b"\x00test-login-only", "unexpected authentication data")


class Peer(socketserver.BaseRequestHandler):
    def send(self, line):
        self.conn.sendall(line.encode()+b"\r\n")

    def line(self):
        b = self.reader.readline(65536)
        require(b.endswith(b"\r\n"), "truncated peer request")
        return b[:-2].decode()

    def expect(self, expected):
        require(self.line() == expected, "unexpected protocol request")

    def upgrade(self):
        self.conn = self.server.tls.wrap_socket(self.conn, server_side=True)
        self.reader = self.conn.makefile("rb")
        bump("tls")

    def handle(self):
        self.conn = self.request
        require(self.client_address[0] == "127.0.0.1", "nonlocal test client")
        self.conn.settimeout(8)
        try:
            if self.server.kind == "SMTP":
                self.reader = self.conn.makefile("rb")
                self.send("220 local fixture")
                self.expect("EHLO [127.0.0.1]")
                self.send("250-fixture\r\n250 STARTTLS")
                self.expect("STARTTLS")
                self.send("220 Ready")
                self.reader.close()
            self.upgrade()
            getattr(self, self.server.kind.lower())()
        except Exception:
            errors.append(traceback.format_exc())
        finally:
            if hasattr(self, "reader"):
                self.reader.close()
            self.conn.close()

    def smtp(self):
        self.expect("EHLO [127.0.0.1]")
        self.send("250-fixture\r\n250-8BITMIME\r\n250-SMTPUTF8\r\n250 AUTH PLAIN")
        auth = self.line()
        require(auth.startswith("AUTH PLAIN "), "missing SMTP login")
        user = base64.b64decode(auth[11:]).split(b"\x00")[1].decode()
        require(user in ("imap@example.test", "pop@example.test"), "nonfixture SMTP user")
        plain(auth[11:], user)
        self.send("235 ready")
        bump("smtpLogin")
        line = self.line()
        if line == "QUIT":
            bump("probeQuit")
            return
        require(line.startswith(f"MAIL FROM:<{user}>"), "wrong account")
        self.send("250 ok")
        rcpt = []
        while True:
            line = self.line()
            if line == "DATA":
                break
            require(line.startswith("RCPT TO:<") and line.endswith("@example.test>"), "unexpected recipient")
            rcpt.append(line[9:-1])
            self.send("250 ok")
        require(rcpt == ["receiver@example.test", "hidden@example.test"], "incomplete SMTP envelope")
        self.send("354 data")
        lines = []
        while True:
            line = self.line()
            if line == ".":
                break
            lines.append(line[1:] if line.startswith("..") else line)
        parsed = BytesParser(policy=policy.default).parsebytes("\r\n".join(lines).encode())
        require(parsed["Subject"] == "本机回环发送" and parsed["Message-ID"], "unexpected MIME")
        require("Bcc" not in parsed and "hidden@example.test" not in "\n".join(lines), "Bcc disclosed")
        verify_content(parsed, user=="imap@example.test")
        if user=="imap@example.test":
            require(parsed["In-Reply-To"]=="<local-imap@example.test>", "wrong reply thread")
        with guard:
            transactions.append(user)
        self.send("250 accepted")
        self.expect("QUIT")

    def pop(self):
        raw = message("POP")
        oversized = (64 << 20) + 1
        self.send("+OK fixture")
        self.expect("USER pop@example.test")
        self.send("+OK")
        self.expect("PASS test-login-only")
        self.send("+OK")
        bump("popLogin")
        while True:
            cmd = self.line()
            if cmd == "QUIT":
                return
            if cmd == "STAT":
                self.send(f"+OK 2 {len(raw) + oversized}")
            elif cmd == "LIST":
                self.send(f"+OK\r\n1 {len(raw)}\r\n2 {oversized}\r\n.")
            elif cmd == "UIDL":
                self.send("+OK\r\n1 test-uidl-item\r\n2 oversized-message\r\n.")
            elif cmd == "RETR 1":
                self.send("+OK")
                self.conn.sendall(raw+b".\r\n")
                bump("popFetch")
            else:
                raise RuntimeError("unexpected POP3 command")

    def imap(self):
        raw = message("IMAP")
        selected = None
        self.send("* OK fixture")
        authenticated = False
        while True:
            tag, cmd = self.line().split(" ", 1)
            with guard:
                flags = " ".join(sorted(state))
                current, uid = location
            if cmd == "LOGOUT":
                return
            if cmd == "CAPABILITY":
                self.send("* CAPABILITY IMAP4rev1 AUTH=PLAIN SASL-IR MOVE UIDPLUS")
            elif cmd.startswith("AUTHENTICATE PLAIN "):
                plain(cmd.split()[-1], "imap@example.test")
                bump("imapLogin")
                authenticated = True
            elif not authenticated:
                raise RuntimeError("unauthenticated request")
            elif cmd == 'LIST "" "*"':
                for folder in folders:
                    self.send(f'* LIST (\\HasNoChildren) "/" "{folder}"')
            elif cmd.startswith(('EXAMINE "', 'SELECT "')):
                selected = cmd.split('"')[1]
                self.send(f"* {int(selected == current)} EXISTS\r\n* OK [UIDVALIDITY {folders[selected]}] ready")
            elif cmd == "UID FETCH 1:* (UID FLAGS RFC822.SIZE)":
                require(selected == current, "stale FETCH target")
                self.send(f"* 1 FETCH (UID {uid} FLAGS ({flags}) RFC822.SIZE {len(raw)})")
            elif cmd.startswith("UID MOVE "):
                target = design if current == "INBOX" else "INBOX"
                require(selected == current and cmd == f'UID MOVE {uid} "{target}"', "wrong UID or folder")
                with guard:
                    location[:] = [target, uid+1]
                    counts["imapMove"] += 1
                self.send(f"* OK [COPYUID {folders[target]} {uid} {uid+1}] moved\r\n* 1 EXPUNGE")
            elif cmd == "UID FETCH 41 (UID FLAGS BODY.PEEK[])":
                self.send(f"* 1 FETCH (UID 41 FLAGS ({flags}) BODY[] {{{len(raw)}}}")
                self.conn.sendall(raw+b")\r\n")
                bump("imapFetch")
            elif cmd.startswith("UID STORE 41 +FLAGS.SILENT "):
                with guard:
                    state.update(cmd.split("(", 1)[1].rstrip(")").split())
                bump("imapStore")
            else:
                raise RuntimeError("unexpected IMAP command")
            self.send(f"{tag} OK done")


def run():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, default=root)
    work = parser.parse_args().work_dir.resolve()
    output = work/"reports/protocols.json"
    output.parent.mkdir(parents=True, exist_ok=True)
    output.unlink(missing_ok=True)
    with tempfile.TemporaryDirectory(prefix="mailgull-peer-") as directory:
        folder = Path(directory)
        tls = issuer(folder)
        servers = []
        ports = {"WITH_MOVE":1, "OVERSIZE_POP":1}
        try:
            for name in ("IMAP", "POP", "SMTP"):
                server = socketserver.ThreadingTCPServer(("127.0.0.1", 0), Peer)
                server.kind = name
                server.tls = tls
                servers.append(server)
                ports[name] = server.server_address[1]
                threading.Thread(target=server.serve_forever, args=(0.02,), daemon=True).start()
            home = folder/"mail"
            home.mkdir(mode=0o700)
            env = dict(os.environ, SSL_CERT_FILE=str(folder/"root.pem"), MAILGULL_HOME=str(home),
                       MAILGULL_QA_PORTS=json.dumps(ports))
            env.pop("SSL_CERT_DIR", None)
            binary = Path(os.environ.get("CARGO_TARGET_DIR", root/"target"))/"debug/mailgull"
            # Exercise the installed-app update path in a disposable bundle.
            contents = folder/"MailGull.app"/"Contents"
            executable = contents/"MacOS"/"MailGull"
            executable.parent.mkdir(parents=True)
            shutil.copy2(binary.resolve(), executable)
            (contents/"Info.plist").write_bytes(plistlib.dumps({
                "CFBundleIdentifier": "test.mailgull.quality", "CFBundlePackageType": "APPL",
                "CFBundleExecutable": "MailGull",
            }))
            proc = subprocess.run([executable, "--ui-test"], env=env, cwd=work, timeout=140)
        finally:
            for server in servers:
                server.shutdown()
                server.server_close()
            if errors:
                print("\n".join(errors), file=sys.stderr)
        print("Loopback events",dict(counts), len(transactions),sorted(state),flush=True)
        require(not errors and proc.returncode == 0, "native TLS workflow failed")
        for file in home.rglob("*"):
            if file.is_file():
                require(b"test-login-only" not in file.read_bytes(), "test secret persisted in local files")
        require(counts["imapFetch"] == counts["popFetch"] == 1 and counts["probeQuit"] >= 6,
                "expected incremental sync and login-only probes")
        require(state == {r"\Seen", r"\Flagged"}, "IMAP state changes missing")
        require(counts["imapMove"] == 2 and location == ["INBOX",43], "IMAP MOVE or COPYUID lost")
        require(transactions == ["imap@example.test", "pop@example.test"], "SMTP transactions mismatch")
        output.write_text(json.dumps({"status":"passed","bind":"127.0.0.1","syntheticAccounts":2,
            "deliveries":len(transactions), "popDeletes":0, "credentialStore":"test process memory",
            "replyReference": True, "forwardAttachment": True, "richText": True,
            "plaintextInData":False,"bccInData":False,"imapFlags":sorted(state), **dict(counts)}, indent=2))


if __name__ == "__main__":
    run()
