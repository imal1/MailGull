#!/usr/bin/env bash
# Measure the shipped Rust and Objective-C sources with their respective LLVM tools.
set -euo pipefail
cd "$(dirname "$0")/.."

export CARGO_TARGET_DIR="$PWD/target/coverage"
export CARGO_LLVM_COV_TARGET_DIR="$CARGO_TARGET_DIR"
export CARGO_TERM_COLOR=never
unset MAILGULL_BENCH_DB MAILGULL_VARIETY MAILGULL_TRACE_GATE MAILGULL_QA_ARCHIVE MAILGULL_QA_PLATFORM MAILGULL_QA_PORTS
output="$PWD/reports/coverage"
mkdir -p "$CARGO_TARGET_DIR" "$output"
work="$(mktemp -d "$PWD/target/coverage-run.XXXXXXXX")"
trap 'rm -rf "$work"' EXIT
rm -f "$output"/{lcov.info,lines.json,tests.log,tests.json,ui.log,protocols.json,visual.json,webkit.json,startup.json}

# Never reuse profiles from a different checkout, test selection or build.
cargo llvm-cov clean --workspace --locked
coverage_env="$(cargo llvm-cov show-env --sh)"
eval "$coverage_env"
python3 -m unittest discover -s tests/qa -p 'test_*.py'
cargo test --locked -- --color never 2>&1 | tee "$output/tests.log" "$work/default.log"
cargo test --locked --features ui-tests --bin mailgull --test startup -- --color never 2>&1 | tee -a "$output/tests.log" "$work/ui-tests.log"
python3 - "$work" "$output" <<'PYTHON'
import json
import sys
from pathlib import Path
from scripts.coverage_report import rust_test_names

work, output = map(Path, sys.argv[1:])
names = rust_test_names((work / "default.log").read_text()) + rust_test_names((work / "ui-tests.log").read_text())
tests = [{"name": name, "status": "passed"} for name in dict.fromkeys(names)]
(output / "tests.json").write_text(json.dumps(tests, indent=2))
PYTHON

python3 scripts/check_bridge.py --coverage-dir "$work"
python3 scripts/check_webkit.py --coverage-dir "$work"
cargo build --locked --features ui-tests --bin mailgull
python3 scripts/check_startup.py --output "$output/startup.json"
python3 scripts/check_protocols.py --work-dir "$work" 2>&1 | tee "$output/ui.log"
python3 - "$work/reports" "$output/ui.log" <<'PYTHON'
import json
import re
import sys
from pathlib import Path

reports, log = map(Path, sys.argv[1:])
visual = json.loads((reports / "visual.json").read_text())
frames = set(re.findall(r"^rendered ([a-z0-9-]+) \(", log.read_text(), re.M))
images = {p.stem for p in (reports / "screens").glob("*.png") if p.stat().st_size > 0}
if visual["status"] != "passed" or len(frames) < 37 or not {"mail-gmail", "mail-gmail-password", "mail-outlook"} <= frames or len(frames) != visual["screens"] or frames != images:
    raise SystemExit("Incomplete Metal UI run")
visual["frames"] = sorted(frames)
(reports / "visual.json").write_text(json.dumps(visual, indent=2))
PYTHON
cp "$work/webkit.json" "$work/reports/"{protocols,visual}.json "$output/"

# Retain test-crate paths such as tests/../src/oauth.rs so that their production
# lines are merged with the same file in the normal application.
cargo llvm-cov report --lcov --no-default-ignore-filename-regex --output-path "$work/rust.info"
python3 scripts/coverage_report.py "$work"/{rust,native,bridge}.info --output "$output"
