#!/usr/bin/env python3
"""Exercise the real WebKit mail preview with a loopback-only resource trap."""
from pathlib import Path
import json
import os
import socket
import subprocess
import tempfile
import threading

root=Path(__file__).resolve().parents[1]
os.chdir(root)
(root/"target").mkdir(exist_ok=True)
report=root/"reports"/"webkit.json"
report.parent.mkdir(exist_ok=True)
report.unlink(missing_ok=True)
frameworks=["AppKit","Security","CoreServices","WebKit","UserNotifications","Quartz","PDFKit"]
sdk=subprocess.check_output(["xcrun","--sdk","macosx","--show-sdk-path"],text=True).strip()
with tempfile.TemporaryDirectory(dir=root/"target",prefix="webkit-") as tmp, socket.socket() as listener:
    exe=Path(tmp)/"WebKitCheck"
    subprocess.run(["xcrun","clang","-fobjc-arc","-fblocks","-I"+sdk+"/usr/include/libxml2",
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
        subprocess.run([exe],input=mail,timeout=25,check=True)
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
