#!/usr/bin/env python3
"""Trace the synthetic GPU benchmark. Only the child MailGull process is targeted."""
import json
from trace_intervals import search_intervals
from release_flags import release_flags
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as ET

root = Path(__file__).resolve().parents[1]
os.chdir(root)
test_bin = root / "target" / "release" / "mailgull"
if "--built" not in sys.argv:
    os.environ["CARGO_ENCODED_RUSTFLAGS"] = release_flags()
    subprocess.run(["cargo","build","--locked","--release","--features","ui-tests","--bin","mailgull"],check=True)

data = root / "target/perf-100000.sqlite"
if not data.is_file():
    raise SystemExit("Run the 100000-message benchmark first")
reports = root / "reports"
reports.mkdir(exist_ok=True)
run = Path(tempfile.mkdtemp(prefix="metal-", dir=root / "target"))
trace = run / "search.trace"
marker = run / "begin"
env = dict(os.environ, MAILGULL_BENCH_DB=str(data), MAILGULL_HOME=str(run / "home"),
           MAILGULL_TRACE_GATE=str(marker))
(run / "reports").mkdir()
binary = run / "MailGullTrace"
shutil.copy2(test_bin,binary)
process = subprocess.Popen([binary, "--bench-offscreen"], env=env, cwd=run)
print(f"Tracing {process.pid} in {run}", flush=True)
try:
    deadline = time.monotonic() + 20
    while not marker.with_suffix(".ready").exists():
        if process.poll() is not None or time.monotonic() > deadline:
            raise RuntimeError(f"Failed to initialize benchmark window, status {process.poll()}")
        time.sleep(.05)
    args = ["xcrun", "xctrace", "record", "--template", "Metal System Trace",
            "--instrument", "Points of Interest", "--no-prompt", "--time-limit", "12s",
            "--output", str(trace), "--attach", str(process.pid)]
    with subprocess.Popen(args, text=True, stderr=subprocess.STDOUT, stdout=subprocess.PIPE) as xct:
        for line in xct.stdout:
            print(line.rstrip(), flush=True)
            if "Ctrl-C" in line or "Ctrl+C" in line:
                marker.touch()
        if xct.wait():
            raise RuntimeError("xctrace recording failed")
    if process.wait(timeout=15) != 0:
        raise RuntimeError("Benchmark failed")
finally:
    if process.poll() is None:
        process.terminate()
        process.wait()
def export(dest, *args):
    subprocess.run(["xcrun", "xctrace", "export", "--input", str(trace),
                    *args, "--output", str(dest)],check=True)
export(run/"toc.xml","--toc")
tree = ET.parse(run/"toc.xml")
attributes = {"type", "return-exit-status", "name", "pid", "termination-reason"}
target = [{k:v for k,v in p.attrib.items() if k in attributes}
          for p in tree.iter("process") if p.get("pid")==str(process.pid)]
result = {"template":"Metal System Trace","trace":str(trace.relative_to(root)),
          "target":target, "pid":process.pid,"mode":"hidden window, synthetic mail",
          "scope":"GPU rendering and readback only, no desktop presentation"}
for key in ["metal-application-command-buffer-submissions", "metal-command-buffer-frame-assignment",
            "metal-command-buffer-completed",
            "metal-command-buffer-error", "os-signpost"]:
    file=run/f"{key}.xml"
    export(file,"--xpath",f'/trace-toc/run[@number="1"]/data/table[@schema="{key}"]')
result["mailSearch"]=search_intervals(run / "os-signpost.xml", process.pid)
gpu = result["mailSearch"]["gpu"]
result["metal-application-command-buffer-submissions"] = gpu["submissions"]
result["metal-command-buffer-completed"] = gpu["completions"]
result["metal-command-buffer-frame-assignment"] = gpu["frame_assignments"]
result["metal-command-buffer-error"] = gpu["errors"]
shutil.copy2(run / "reports/gpu-offscreen.json",reports / "instrumented.json")
(reports / "metal.json").write_text(json.dumps(result,indent=2))
print({"readback":result["mailSearch"]["warm"], "gpu":gpu["warm"], "paired":gpu["matched"]})
if gpu["errors"] or result["mailSearch"]["warm"]["n"] != 300 or gpu["matched"] != 315:
    raise SystemExit("Missing Metal intervals or GPU command failed")
if max(result["mailSearch"]["warm"]["p95"], gpu["warm"]["p95"]) > 30:
    raise SystemExit("Instrumented first page exceeded 30 ms at P95")
