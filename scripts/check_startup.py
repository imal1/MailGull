#!/usr/bin/env python3
"""Run synthetic search and font checks only in the isolated ui-tests build."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
cli = argparse.ArgumentParser(description=__doc__)
cli.add_argument("--output", type=Path, default=root / "reports/startup.json")
output = cli.parse_args().output
target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target"))
executable = (target / "debug/mailgull").resolve()
output.unlink(missing_ok=True)
with tempfile.TemporaryDirectory(prefix="mailgull-self-check-") as directory:
    home = Path(directory) / "mail"
    home.mkdir(mode=0o700)
    env = dict(os.environ, MAILGULL_HOME=str(home), HOME=directory, CFFIXED_USER_HOME=directory)
    raw = subprocess.check_output([executable, "--self-check"], text=True, env=env, cwd=directory, timeout=55)
    data = json.loads(raw.strip().splitlines()[-1])
    if (data["status"] != "passed" or data["sqliteVersion"] < 3054000 or data["fonts"] <= 0 or data["glyphs"] <= 0
            or [(c["query"], c["rows"]) for c in data["checks"]] != [("in:inbox", 1), ("subject:MailGull", 1)]):
        raise SystemExit("Hidden window self-check failed")
    # Exercise both configured sign-in routes in a separate test executable.
    # The platform bridge records the URLs locally and refuses to open them.
    case = "ui::window_tests::isolated_startup_and_denied_system_operations"
    configured = dict(os.environ, MAILGULL_QA_EXPECT_REGISTERED="1",
                      MAILGULL_GOOGLE_CLIENT_ID="synthetic.apps.googleusercontent.com",
                      MAILGULL_MICROSOFT_CLIENT_ID="12345678-1111-2222-3333-444444444444")
    status = subprocess.check_output(["cargo", "test", "--locked", "--features", "ui-tests",
                                      "--bin", "mailgull", case, "--", "--exact", "--color", "never"],
                                     text=True, env=configured, cwd=root)
    if "test result: ok. 1 passed; 0 failed; 0 ignored;" not in status:
        raise SystemExit("Configured sign-in routes were not checked")
    data["simulatedBrowserRoutes"] = ["Google", "Microsoft"]
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(data, ensure_ascii=False, indent=2))
    print("Isolated search, font and index checks passed")
