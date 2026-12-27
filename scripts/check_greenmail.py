#!/usr/bin/env python3
"""Additional independent IMAP/POP3/SMTP interop. No downloads and no real accounts."""
from email.parser import BytesParser
from email import policy
from pathlib import Path
import hashlib
import imaplib
import json
import os
import poplib
import smtplib
import socket
import ssl
import subprocess
import sys
import tempfile
import time

from check_protocols import issuer, require, root, sample, verify_content


HOST = "127.0.0.1"
PASSWORD = "test-login-only"
VERSION = "2.1.19"
JAR_DIGEST = "0c605452f271d1c4e5a8f063f289b52703440f09fc53f9a835819175c15b5be8"


def check(client, where):
    status, rows = client
    require(status == "OK", f"GreenMail {where} failure")
    return rows


def verify_imap(user, port, tls):
    with imaplib.IMAP4_SSL(HOST,port,ssl_context=tls,timeout=8) as inbox:
        check(inbox.login(user+"@example.test",PASSWORD), "login")
        total = int(check(inbox.select("INBOX",readonly=True),"select")[0])
        if user == "imap":
            require(total == 1,"Unexpected IMAP message count")
            flags = check(inbox.fetch("1","(FLAGS)"),"flags")[0].lower()
            require(b"\\seen" in flags and b"\\flagged" in flags, "GreenMail IMAP flags missing")
            return
        require(total == 2,"Unexpected local SMTP transaction count")
        senders = set()
        for n in range(1, total+1):
            raw = check(inbox.fetch(str(n),"(BODY.PEEK[])"),"retrieve")[0][1]
            parsed = BytesParser(policy=policy.default).parsebytes(raw)
            require(parsed["Subject"] == "本机回环发送" and parsed["Message-ID"],"MIME subject or ID")
            require("Bcc" not in parsed, "Blind recipient header present")
            verify_content(parsed, parsed["From"].addresses[0].addr_spec=="imap@example.test")
            senders.add(parsed["From"].addresses[0].addr_spec)
        require(senders=={"imap@example.test","pop@example.test"},"Mailbox identity mismatch")


def test(folder, ports, upgrade):
    tls = ssl.create_default_context(cafile=str(folder/"root.pem"))
    with smtplib.SMTP(HOST,ports["SMTP"],local_hostname="localhost",timeout=8) as smtp:
        smtp.starttls(context=tls)
        smtp.login("reader@example.test",PASSWORD)
        for name in ["IMAP","POP"]:
            item = sample(name)
            require(not smtp.send_message(item), "Local SMTP initialization rejected")
    data = folder/"data"
    data.mkdir(mode=0o700)
    client_ports = ports if not upgrade else {
        "IMAP": ports["IMAP_STARTTLS"], "POP": ports["POP_STLS"],
        "SMTP": ports["SMTPS"], "UPGRADE_INCOMING": 1}
    env = dict(os.environ, MAILGULL_HOME=str(data), MAILGULL_QA_PORTS=json.dumps(client_ports),
               SSL_CERT_FILE=str(folder/"root.pem"))
    env.pop("SSL_CERT_DIR",None)
    status = subprocess.run([root/"target/debug/mailgull","--ui-test"], env=env, timeout=140)
    require(status.returncode==0,"Native mail workflow failed")
    for user in ("imap","receiver","hidden"):
        verify_imap(user,ports["IMAP"],tls)
    pop = poplib.POP3_SSL(HOST,ports["POP"],context=tls,timeout=8)
    try:
        pop.user("pop@example.test")
        pop.pass_(PASSWORD)
        require(pop.stat()[0] == 1, "POP3 server copy missing")
    finally:
        pop.quit()


def run(jar,upgrade):
    jar = Path(jar).resolve(strict=True)
    sha = hashlib.sha256(jar.read_bytes()).hexdigest()
    require(sha == JAR_DIGEST,"Use the GreenMail standalone version in README.md")
    output=root/"reports/greenmail.json"
    output.unlink(missing_ok=True)
    with tempfile.TemporaryDirectory(prefix="mailgull-interop-") as name:
        folder=Path(name)
        issuer(folder)
        subprocess.run(["/usr/bin/openssl","pkcs12","-export","-out","test.p12","-inkey","test.key",
                        "-in","server.pem","-certfile","root.pem","-password","pass:temporary"], cwd=folder,
                       stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True)
        users=",".join(f"{u}:{PASSWORD}@example.test" for u in ("imap","pop","reader","receiver","hidden"))
        args=["java","-Djava.awt.headless=true","-Dgreenmail.api.port=0","-Dgreenmail.hostname="+HOST,
              "-Dgreenmail.users.login=email","-Dgreenmail.users="+users,
              "-Dgreenmail.tls.keystore.file="+str(folder/"test.p12"),
              "-Dgreenmail.tls.keystore.password=temporary","-Dgreenmail.tls.key.password=temporary"]
        sockets=[]
        ports={}
        services=[("IMAP","imaps"),("POP","pop3s"),("SMTP","smtp")]
        if upgrade:
            services.extend([("IMAP_STARTTLS","imap"),("POP_STLS","pop3"),("SMTPS","smtps")])
        for key,kind in services:
            s=socket.socket()
            s.bind((HOST,0))
            ports[key]=s.getsockname()[1]
            sockets.append(s)
            args.extend([f"-Dgreenmail.{kind}.hostname={HOST}",f"-Dgreenmail.{kind}.port={ports[key]}"])
        for s in sockets:
            s.close()
        with (folder/"server.log").open("w") as log:
            proc=subprocess.Popen([*args,"-jar",jar], cwd=folder,stdout=log,stderr=subprocess.STDOUT)
            try:
                end=time.monotonic()+16
                while True:
                    require(proc.poll() is None and time.monotonic()<end,"Cannot start isolated GreenMail")
                    try:
                        with socket.create_connection((HOST,ports["SMTP"]), timeout=0.5) as probe:
                            if probe.recv(1024).startswith(b"220"):
                                break
                    except OSError:
                        time.sleep(0.1)
                test(folder,ports,upgrade)
            except Exception:
                print((folder/"server.log").read_text(errors="replace")[-1500:],file=sys.stderr)
                raise
            finally:
                proc.terminate()
                try:
                    proc.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
        result={"status":"passed","server":"GreenMail standalone "+VERSION,"sha256":sha,
                "bind":HOST,"accounts":2,"imapFlagged":True,"imapSeen":True,"popRetained":True,
                "smtpDeliveries":2,"bccDelivered":2,"bccHeader":False,
                "replyReference":True, "forwardAttachment":True, "richText":True,
                "tls":["IMAP STARTTLS","POP3 STLS","SMTPS"] if upgrade else ["IMAPS","POP3S","SMTP STARTTLS"]}
        print("Independent GreenMail workflow passed.", result["tls"],flush=True)
        return result


if __name__ == "__main__":
    runs = [run(sys.argv[1],mode) for mode in (False,True)]
    (root/"reports/greenmail.json").write_text(json.dumps(runs,indent=2))
