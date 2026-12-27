#!/usr/bin/env python3
"""Measure IMAP and POP3 search during unrelated local writes to disposable WAL databases."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from pathlib import Path
from threading import Event
import hashlib
import json
import os
import sqlite3
import subprocess
import tempfile
import time

import measure
from measure_mail import prepare

INTERVAL = 0.16
BATCH = 8
UNREAD = 2


def change_flags(path, stop, start):
    # No account directory, keychain, model or mail server. Only change local
    # flags on the synthetic clone. Ordinary SQLite triggers notify the index.
    commits = []
    with closing(sqlite3.connect(path)) as db:
        if (db.execute("PRAGMA journal_mode").fetchone() != ("wal",)
                or db.execute("SELECT value FROM kv WHERE key='fixture'").fetchone() != ("mixed-v2",)):
            raise ValueError("Expected a disposable WAL copy of the synthetic mailbox")
        db.execute("PRAGMA foreign_keys=ON")
        db.execute("PRAGMA synchronous=NORMAL")
        number = 0
        while not stop.wait(INTERVAL):
            with db:
                for _ in range(BATCH):
                    number += 1
                    idx = number * 1729 % 100000 + 1
                    flags, tags = db.execute("SELECT flags,labels FROM mail WHERE id=?", (idx,)).fetchone()
                    tags = json.loads(tags)
                    if ("UNREAD" in tags) != bool(flags & UNREAD):
                        raise ValueError("Inconsistent synthetic mailbox")
                    if flags & UNREAD:
                        tags.remove("UNREAD")
                        db.execute("DELETE FROM tags WHERE mail=? AND tag='unread'", (idx,))
                    else:
                        tags.append("UNREAD")
                        db.execute("INSERT INTO tags(mail,tag) VALUES(?,'unread')", (idx,))
                    db.execute("UPDATE mail SET flags=?,labels=? WHERE id=?",
                               (flags ^ UNREAD, json.dumps(tags, separators=(",", ":")), idx))
            commits.append((time.monotonic() - start) * 1000)
    return commits


def trial(binary, protocol, path, queries):
    subprocess.run(["cp", "-c", measure.DATA, path], check=True)
    account = prepare(path, protocol == "IMAP")
    stop = Event()
    with ThreadPoolExecutor(max_workers=1) as pool:
        job = pool.submit(change_flags, path, stop, time.monotonic())
        try:
            report = measure.run(binary, "--bench-offscreen", "gpu-input.json", {
                "MAILGULL_VARIETY": "edited", "MAILGULL_BENCH_DB": str(path)})
        finally:
            stop.set()
        commits = job.result()
    with closing(sqlite3.connect(path)) as db:
        mismatch = db.execute(
            "SELECT count(*) FROM mail m WHERE ((m.flags & 2)!=0) != "
            "EXISTS(SELECT 1 FROM tags t WHERE t.tag='unread' AND t.mail=m.id)").fetchone()
        if mismatch != (0,) or db.execute("PRAGMA quick_check").fetchone() != ("ok",):
            raise ValueError("Inconsistent flags, tags or database")
    if (len(commits) < 6 or report["queries"] != queries
            or report["protocol"] != [protocol, True, True]
            or not all(t > 0 for t in report["paint_readback_ms"])):
        raise ValueError("Missing writes, input, protocol configuration or rendered results")
    report.update(writer={"intervalMs": int(INTERVAL * 1000), "batch": BATCH,
                          "commitsMs": commits, "field": "UNREAD", "transport": False},
                  account=account, stats=measure.stats(report["samples"]),
                  qaBinary=hashlib.sha256(binary.read_bytes()).hexdigest())
    return report


def main():
    root = measure.ROOT
    binary = root / "target/release/mailgull"
    if b"--bench-offscreen" not in binary.read_bytes():
        raise SystemExit("Run this test with the ui-tests build from scripts/measure.py")
    wal = Path(str(measure.DATA) + "-wal")
    if wal.exists() and wal.stat().st_size:
        raise SystemExit("Uncheckpointed benchmark corpus")
    out = measure.REPORTS
    queries = json.loads((out / "gpu-input.json").read_text())["queries"]
    # The UI harness writes its report relative to the working directory.
    # Keep it separate from the reference measurements even on interruption.
    for protocol in ("IMAP", "POP3"):
        with tempfile.TemporaryDirectory(dir=root / "target", prefix="wal-") as folder:
            try:
                os.chdir(folder)
                measure.REPORTS = Path(folder) / "reports"
                measure.REPORTS.mkdir()
                report = trial(binary, protocol, Path(folder) / "inbox.sqlite", queries)
            finally:
                measure.REPORTS = out
                os.chdir(root)
        (out / f"wal-{protocol.lower()}.json").write_text(json.dumps(report, indent=2))
        print(protocol, len(report["writer"]["commitsMs"]), "transactions", report["stats"])


if __name__ == "__main__":
    main()
