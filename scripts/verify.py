#!/usr/bin/env python3
"""Repeatable offline-capable verification. No user mail or desktop automation."""
from pathlib import Path
import argparse
import json
import os
import re
import subprocess
import sys
from coverage_report import rust_test_names
from release_flags import release_flags

root = Path(__file__).resolve().parents[1]
os.chdir(root)
os.environ["CARGO_TARGET_DIR"] = str(root / "target")
reports = root / "reports"
logs = reports / "logs"
logs.mkdir(exist_ok=True, parents=True)
(root / "target").mkdir(exist_ok=True)
cli = argparse.ArgumentParser(description=__doc__)
cli.add_argument("--trace", action="store_true", help="Record the hidden benchmark with Xcode Instruments")
cli.add_argument("--models", action="store_true", help="GET the model list from the local Magpie port")
cli.add_argument("--offline", action="store_true", help="Require cached Cargo dependencies and Tokei")
cli.add_argument("--greenmail", type=Path, help="Local GreenMail standalone 2.1.19 jar for additional interoperability tests")
args = cli.parse_args()
if args.offline:
    os.environ["CARGO_NET_OFFLINE"] = "true"
for key in ("MAILGULL_BENCH_DB", "MAILGULL_VARIETY", "MAILGULL_TRACE_GATE", "MAILGULL_QA_ARCHIVE", "MAILGULL_QA_PLATFORM", "MAILGULL_QA_PORTS"):
    os.environ.pop(key, None)
for name in ("visual", "protocols", "greenmail", "tests", "acceptance", "benchmarks", "verification", "install", "startup", "upgrade"):
    (reports / (name+".json")).unlink(missing_ok=True)
results = []


def execute(label, *cmd, home=None):
    log = logs / f"{label}.log"
    print(f"[{label}] {' '.join(cmd)}", flush=True)
    env = dict(os.environ)
    if home:
        env["MAILGULL_HOME"] = home
    with log.open("w") as output:
        proc = subprocess.run(cmd, stdout=output, stderr=subprocess.STDOUT, env=env)
    data = log.read_text()
    item = {"name":label, "command":list(cmd), "log":str(log.relative_to(root)), "exit":proc.returncode}
    results.append(item)
    (reports / "verification.json").write_text(json.dumps(results, indent=2))
    if proc.returncode:
        print(data[-3600:], file=sys.stderr)
        raise SystemExit(proc.returncode)
    return data


execute("format", "cargo", "fmt", "--all", "--", "--check")
for label, extra in (("lint", []), ("lint-qa", ["--features", "ui-tests"])):
    execute(label, "cargo", "clippy", "--locked", "--all-targets", *extra, "--", "-D", "warnings")
names = rust_test_names(execute("rust-tests", "cargo", "test", "--locked", "--", "--color", "never"))
names += rust_test_names(execute("rust-ui-tests", "cargo", "test", "--locked", "--features", "ui-tests",
                                "--bin", "mailgull", "--test", "startup", "--", "--color", "never"))
tests = [{"name":name, "status":"passed"} for name in dict.fromkeys(names)]
execute("coverage-gate", sys.executable, "-m", "unittest", "discover", "-s", "tests/qa", "-p", "test_*.py")
execute("bridge", sys.executable, "scripts/check_bridge.py")
execute("ui-build", "cargo", "build", "--locked", "--features", "ui-tests", "--bin", "mailgull")
execute("startup", sys.executable, "scripts/check_startup.py")
tests.append({"name":"隔离窗口字体、索引和双查询自检", "status":"passed"})
if args.greenmail:
    execute("greenmail", sys.executable, "scripts/check_greenmail.py", str(args.greenmail))
    tests.append({"name":"GreenMail 六种加密收发组合及独立收件箱核对", "status":"passed"})
ui_log = execute("ui", sys.executable, "scripts/check_protocols.py")
if json.loads((reports/"protocols.json").read_text())["status"] != "passed":
    raise SystemExit("Incomplete mail workflow")
ui = json.loads((reports/"visual.json").read_text())
frames = re.findall(r"^rendered ([a-z0-9-]+) \(", ui_log, re.M)
if (ui["status"] != "passed" or ui["screens"] != len(set(frames)) or ui["screens"] < 37 or
        not all((reports/"screens"/f"{name}.png").is_file() for name in frames)):
    raise SystemExit("Incomplete native QA run")
ui["frames"] = frames
(reports/"visual.json").write_text(json.dumps(ui, ensure_ascii=False, indent=2))
tests.append({"name":"原生窗口操作、Metal 绘制和本机模型协议联调", "status":"passed"})
tests.append({"name":"原生双账号回环 TLS 收发、标记回写、搜索与断开授权", "status":"passed"})
execute("webkit",sys.executable,"scripts/check_webkit.py")
web = json.loads((reports/"webkit.json").read_text())
if (web["status"] != "passed" or web["persistent"] or web["contentJavascript"]
        or web["remoteResourceAttempts"] or web["unexpectedNavigation"]
        or not web["textVisible"] or not web["inlineImageDecoded"]):
    raise SystemExit("WebKit safety verification failed")
tests.append({"name":"WebKit 实际载入邮件、显示内嵌图片与阻断跟踪请求", "status":"passed"})
(reports/"tests.json").write_text(json.dumps(tests, ensure_ascii=False, indent=2))
execute("language", sys.executable, "scripts/source_share.py")
if args.models:
    execute("model-list", "cargo", "run", "--locked", "--example", "check_model")
os.environ["CARGO_ENCODED_RUSTFLAGS"] = release_flags()
execute("engine", "cargo", "run", "--locked", "--release", "--example", "bench", "--", "100000")
execute("render", sys.executable, "scripts/measure.py", "--pairs")
execute("mail-render", sys.executable, "scripts/measure_mail.py")
execute("mail-writes", sys.executable, "scripts/measure_mail_writes.py")
if args.trace:
    execute("metal", sys.executable, "scripts/metal_trace.py", "--built")
execute("package", "bash", "scripts/package.sh")
execute("roundtrip", sys.executable, "scripts/archive.py")
execute("upgrade", sys.executable, "scripts/check_upgrade.py")
execute("report", sys.executable, "scripts/evidence.py")
execute("delivery", sys.executable, "scripts/delivery.py")
print("Verification complete. See docs/VALIDATION.md and reports/verification.json.", flush=True)
