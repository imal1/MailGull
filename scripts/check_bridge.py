#!/usr/bin/env python3
"""Verify the macOS bridge using a local HTTP peer and an ephemeral file."""
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import argparse
import os
import subprocess
import tempfile
import threading


class Peer(BaseHTTPRequestHandler):
    def reply(self, status, data, location=None):
        self.send_response(status)
        self.send_header("Content-Length", str(len(data)))
        if location:
            self.send_header("Location", location)
        self.end_headers()
        self.wfile.write(data)
        self.server.requests.append((self.command, self.path))

    def do_POST(self):
        if (self.path == "/post" and self.headers.get("Authorization") == "Bearer fixture"
                and self.headers.get("Content-Type") == "text/plain"
                and self.rfile.read(int(self.headers["Content-Length"])) == b"mail"):
            self.reply(200, b"accepted")
        else:
            self.reply(400, b"")

    def do_GET(self):
        if (self.headers.get("User-Agent") != "MailGullTest"
                or self.headers.get("Accept") != "application/json"):
            self.reply(400, b"")
        elif self.path == "/redirect" and self.headers.get("Authorization") == "Bearer fixture":
            self.reply(302, b"", "/blocked")
        elif self.path == "/" and "Authorization" not in self.headers:
            self.reply(200, b"{}")
        else:
            self.reply(403, b"")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--coverage-dir", type=Path)
    folder = parser.parse_args().coverage_dir
    root = Path(__file__).resolve().parents[1]
    frameworks = ["AppKit", "Security", "CoreServices", "WebKit", "UserNotifications", "Quartz", "PDFKit"]
    sdk = subprocess.check_output(["xcrun", "--sdk", "macosx", "--show-sdk-path"], text=True).strip()
    flags = ["-fprofile-instr-generate", "-fcoverage-mapping"] if folder else []
    with tempfile.TemporaryDirectory() as tmp, HTTPServer(("127.0.0.1", 0), Peer) as server:
        temp = Path(tmp)
        executable = temp / "Bridge"
        attachment = temp / "mail.eml"
        attachment.write_bytes(b"test")
        subprocess.run(["xcrun", "clang", *flags, "-fobjc-arc", "-fblocks", "-I"+sdk+"/usr/include/libxml2",
                        "-Wall", "-Werror", "-mmacosx-version-min=14.0", root/"tests/qa/bridge.m",
                        "-lsqlite3", "-lxml2", *(v for name in frameworks for v in ("-framework", name)),
                        "-o", executable], check=True)
        server.requests = []
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            subprocess.run([executable, f"http://127.0.0.1:{server.server_port}", attachment], check=True,
                           timeout=30, env=dict(os.environ, LLVM_PROFILE_FILE=str(temp/"bridge.profraw")))
        finally:
            server.shutdown()
            thread.join()
        if server.requests != [("POST", "/post"), ("GET", "/redirect"), ("GET", "/")]:
            raise SystemExit("Unexpected bridge requests")
        if folder:
            folder.mkdir(parents=True, exist_ok=True)
            profile = temp/"bridge.profdata"
            subprocess.run(["xcrun", "llvm-profdata", "merge", "-sparse",
                            temp/"bridge.profraw", "-o", profile], check=True)
            with (folder/"bridge.info").open("w") as output:
                subprocess.run(["xcrun", "llvm-cov", "export", executable, "-format=lcov",
                                f"-instr-profile={profile}"], stdout=output, check=True)


if __name__ == "__main__":
    main()
