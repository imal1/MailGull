#!/usr/bin/env python3
"""Exercise the real WebKit mail preview with a loopback-only resource trap."""
from pathlib import Path
import argparse
import json
import os
import socket
import subprocess
import tempfile
import threading

parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument("--coverage-dir", type=Path)
coverage=parser.parse_args().coverage_dir
root=Path(__file__).resolve().parents[1]
os.chdir(root)
(root/"target").mkdir(exist_ok=True)
report=(coverage or root/"reports")/"webkit.json"
report.parent.mkdir(exist_ok=True)
report.unlink(missing_ok=True)
frameworks=["AppKit","Security","CoreServices","WebKit","UserNotifications","Quartz","PDFKit"]
sdk=subprocess.check_output(["xcrun","--sdk","macosx","--show-sdk-path"],text=True).strip()
with tempfile.TemporaryDirectory(dir=root/"target",prefix="webkit-") as tmp, socket.socket() as listener:
    exe=Path(tmp)/"WebKitCheck"
    flags=["-fprofile-instr-generate","-fcoverage-mapping"] if coverage else []
    subprocess.run(["xcrun","clang",*flags,"-fobjc-arc","-fblocks","-I"+sdk+"/usr/include/libxml2",
                    "-Wall","-Werror","-mmacosx-version-min=14.0","tests/qa/webkit.m","-lsqlite3","-lxml2",
                    *(value for name in frameworks for value in ("-framework",name)),"-o",exe],check=True)
    listener.bind(("127.0.0.1",0))
    listener.listen()
    listener.settimeout(.15)
    port=listener.getsockname()[1]
    mail=subprocess.check_output(["cargo","run","--locked","--example","check_html","--",str(port)])
    stop=threading.Event()
    attempts=[]
    def observe():
        while not stop.is_set():
            try:
                conn,_=listener.accept()
            except TimeoutError:
                continue
            with conn:
                attempts.append(True)
                try:
                    conn.sendall(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                except OSError:
                    pass
    thread=threading.Thread(target=observe)
    thread.start()
    try:
        env = os.environ.copy()
        if coverage:
            env["LLVM_PROFILE_FILE"] = str(Path(tmp)/"webkit.profraw")
        subprocess.run([exe],input=mail,env=env,timeout=25,check=True)
        if coverage:
            coverage.mkdir(parents=True, exist_ok=True)
            profile = Path(tmp)/"webkit.profdata"
            subprocess.run(["xcrun", "llvm-profdata", "merge", "-sparse",
                            Path(tmp)/"webkit.profraw", "-o", profile], check=True)
            with (coverage/"native.info").open("w") as output:
                subprocess.run(["xcrun", "llvm-cov", "export", exe, "-format=lcov",
                                f"-instr-profile={profile}"], stdout=output, check=True)
    finally:
        stop.set()
        thread.join()
    if attempts:
        raise SystemExit("Unexpected request from the mail preview")
    proof={"status":"passed","scope":"synthetic HTML in a hidden WKWebView, isolated host DOM assertions",
           "persistent":False,"contentJavascript":False,"remoteResourceAttempts":len(attempts),
           "textVisible":True,"inlineImageDecoded":True,"unexpectedNavigation":False}
    report.write_text(json.dumps(proof,indent=2))
    print(json.dumps(proof))
