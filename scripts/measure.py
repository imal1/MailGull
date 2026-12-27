#!/usr/bin/env python3
"""Launch independent benchmark processes and retain every sample."""
import argparse
import json
import math
import os
from pathlib import Path
import subprocess
import sqlite3
import tempfile
from release_flags import release_flags

ROOT = Path(__file__).resolve().parents[1]
REPORTS = ROOT / "reports"
DATA = ROOT / "target/perf-100000.sqlite"
os.chdir(ROOT)


def stats(values):
    ordered = sorted(values)
    def quantile(p):
        return ordered[math.ceil(len(ordered) * p) - 1]
    return {"n":len(ordered), "p50":quantile(.5), "p95":quantile(.95),
            "p99":quantile(.99), "max":ordered[-1]}


def run(binary, option, name, extra=None):
    out = REPORTS / name
    out.unlink(missing_ok=True)
    with tempfile.TemporaryDirectory(prefix="bench-", dir=ROOT / "target") as home:
        env = dict(os.environ, MAILGULL_HOME=home, MAILGULL_BENCH_DB=str(DATA))
        env.pop("MAILGULL_VARIETY", None)
        env.pop("MAILGULL_TRACE_GATE", None)
        env.update(extra or {})
        subprocess.run([str(binary),option], check=True, env=env, timeout=110)
    result = json.loads(out.read_text())
    if result["records"] != 100000 or result["page"] != 50 or len(result["samples"]) != 300:
        raise ValueError("Unexpected fixture size, page size or number of samples")
    return result


def fresh_file(binary, control=False):
    if Path(str(DATA)+"-wal").exists() and Path(str(DATA)+"-wal").stat().st_size:
        raise SystemExit("Benchmark database still has uncheckpointed writes")
    with tempfile.TemporaryDirectory(prefix="startup-", dir=ROOT / "target") as tmp:
        new_path = Path(tmp) / "inbox.sqlite"
        subprocess.run(["cp", "-c", str(DATA), str(new_path)], check=True)
        # Only edit the disposable clone. The control runs the same search
        # binary and corpus, with the optional posting maps unavailable.
        if control:
            db = sqlite3.connect(new_path)
            try:
                if db.execute("SELECT value FROM kv WHERE key='fixture'").fetchone() != ("mixed-v2",):
                    raise ValueError("Only synthetic fixtures can be used for the control")
                db.execute("DELETE FROM kv WHERE key='frequent_through'")
                db.commit()
            finally:
                db.close()
        last_run = (REPORTS / "gpu-offscreen.json").read_bytes() if (REPORTS / "gpu-offscreen.json").exists() else None
        try:
            record=run(binary,"--bench-offscreen","gpu-offscreen.json",{"MAILGULL_BENCH_DB":str(new_path)})
            if not control:
                (REPORTS/"new-file.json").write_text(json.dumps(record, indent=2))
        finally:
            if last_run:
                (REPORTS / "gpu-offscreen.json").write_bytes(last_run)
    return record


def compare_copies(binary):
    runs = {"base":[],"accelerated":[]}
    for number in range(4):
        for name in (("base","accelerated") if number%2==0 else ("accelerated","base")):
            record=fresh_file(binary,control=name=="base")
            runs[name].append(record)
    all_runs=runs["base"]+runs["accelerated"]
    if any(r["queries"]!=all_runs[0]["queries"] or len(r["first_samples"])!=15 for r in all_runs):
        raise ValueError("The paired trials did not run the same first queries")
    result = {"unit":"ms","copies":len(all_runs),"repeats":4,"order":"AB BA AB BA",
              "scope":"isolated APFS clones, same release ui-tests binary, FTS only vs frequent terms, no cache purge",
              "runs":runs}
    for name,group in runs.items():
        result[name]={"first":stats([x for r in group for x in r["first_samples"]]),
                      "startup":stats([r["process_to_frame_ms"] for r in group]),
                      "warm":stats([x for r in group for x in r["samples"]])}
    (REPORTS/"paired-files.json").write_text(json.dumps(result,indent=2))
    return result


def main():
    args = argparse.ArgumentParser()
    args.add_argument("--visible", action="store_true", help="Requires an unlocked display and a production package")
    args.add_argument("--built", action="store_true", help="Reuse a release binary just built with ui-tests")
    args.add_argument("--runs", type=int, default=3)
    args.add_argument("--pairs", action="store_true", help="Also compare fresh APFS copies with and without frequent-term postings")
    opts = args.parse_args()
    if opts.runs < 1:
        raise SystemExit("Choose at least one process")
    REPORTS.mkdir(exist_ok=True)
    if not DATA.is_file():
        raise SystemExit("Run cargo run --release --example bench -- 100000 first")
    if opts.visible:
        binary = ROOT / "dist/MailGull.app/Contents/MacOS/MailGull"
        flag, name, tag = "--bench-ui", "ui.json", "display"
    else:
        if not opts.built:
            os.environ["CARGO_ENCODED_RUSTFLAGS"] = release_flags()
            subprocess.run(["cargo","build","--locked","--release","--features","ui-tests","--bin","mailgull"], check=True)
        binary = ROOT / "target/release/mailgull"
        flag, name, tag = "--bench-offscreen", "gpu-offscreen.json", "offscreen"
    summary = REPORTS / f"{tag}-runs.json"
    summary.unlink(missing_ok=True)
    phases = []
    for i in range(opts.runs):
        sample = run(binary, flag, name)
        (REPORTS / f"{tag}-{i+1}.json").write_text(json.dumps(sample, indent=2))
        phases.append(sample)
    warm = stats([x for s in phases for x in s["samples"]])
    first = stats([x for s in phases for x in s["first_samples"]])
    if warm["n"] != 300 * opts.runs or first["n"] != 15 * opts.runs:
        raise ValueError("Incomplete run")
    report = {"scope":phases[0]["scope"],"records":100000, "page":50,"unit":"ms","processes":opts.runs,
              "first":first, "warm":warm, "target":30,
              "process_to_frame_ms":[s.get("process_to_frame_ms") for s in phases],
              "initial_frame_ms":[s["initial_frame_ms"] for s in phases],
              "runs":[{k:s[k] for k in ["first","warm"]} for s in phases]}
    if not opts.visible:
        extra=run(binary,flag,"gpu-varied.json",{"MAILGULL_VARIETY":"1"})
        report["distinct"]=extra["stats"]
        typed=run(binary,flag,"gpu-input.json",{"MAILGULL_VARIETY":"edited"})
        if typed["queries"] != extra["queries"]:
            raise ValueError("Editor measurement must run the same queries")
        report["editor"]=typed["stats"]
        # A new file identity gives an additional first-use observation.
        # Never flush host caches or change machine-wide I/O settings.
        if opts.pairs:
            data=compare_copies(binary)
            record=data["runs"]["accelerated"][-1]
            report["paired"]={k:data[k] for k in ("base","accelerated")}
        else:
            record=fresh_file(binary)
        report["new_file"]={k:record[k] for k in ("process_to_frame_ms","initial_frame_ms","first","warm")}
    report["p95_passed"] = all(report[k]["p95"] <= 30 for k in ("warm","distinct","editor") if k in report)
    summary.write_text(json.dumps(report, indent=2))
    print(json.dumps(report))
    if not report["p95_passed"]:
        raise SystemExit("First page search latency exceeds 30 ms")


if __name__ == "__main__":
    main()
