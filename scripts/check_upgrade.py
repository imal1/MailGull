#!/usr/bin/env python3
"""Send the final signed archive through the updater in a disposable install."""
import hashlib
import json
import os
from pathlib import Path
import subprocess

root = Path(__file__).resolve().parents[1]
archive = root / "dist/MailGull-arm64.zip"
report = root / "reports/upgrade.json"
report.unlink(missing_ok=True)
install = json.loads((root / "reports/install.json").read_text())
if install["sha256"] != hashlib.sha256(archive.read_bytes()).hexdigest():
    raise SystemExit("Archive changed after the packaging checks")
case = "update::tests::loopback_download_redirect_verify_and_atomic_swap"
env = dict(os.environ, MAILGULL_QA_ARCHIVE=str(archive))
# Reuse the normal unit-test build, without release path remapping.
env.pop("CARGO_ENCODED_RUSTFLAGS", None)
result = subprocess.run(["cargo", "test", "--locked", "--lib", case, "--", "--exact", "--color", "never"],
                        cwd=root, env=env, text=True, stdout=subprocess.PIPE)
print(result.stdout)
if result.returncode or "test result: ok. 1 passed; 0 failed; 0 ignored;" not in result.stdout:
    raise SystemExit("Packaged upgrade did not run to completion")
report.write_text(json.dumps({"status":"passed", "from":"0.1.1", "to":install["version"],
                               "sha256":install["sha256"], "relaunch":False, "isolated":True}, indent=2))
