#!/usr/bin/env python3
"""Measure authored production sources with Tokei, independently of Cargo caches."""
from pathlib import Path
import json
import os
import re
import shutil
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
os.chdir(root)
reports = root / "reports"
reports.mkdir(exist_ok=True)
tool = Path("target/tools/bin/tokei")
if not tool.is_file():
    if shutil.which("tokei"):
        tool = Path(shutil.which("tokei"))
    else:
        subprocess.run(["cargo", "install", "--root", str(root / "target/tools"),
                        "--locked", "--version", "15.0.0", "tokei"], check=True)
with tempfile.TemporaryDirectory(prefix="mailgull-tokei-") as dirname:
    work = Path(dirname)
    for src in Path("src").rglob("*"):
        if not src.is_file():
            continue
        dst = work / src
        dst.parent.mkdir(exist_ok=True, parents=True)
        if src.suffix != ".rs":
            shutil.copyfile(src, dst)
            continue
        body = src.read_text()
        # Test modules in this crate are always the last item of a module.
        marker = re.search(r"(?m)^#\[cfg\(test\)\]\s*(?:#\[path[^\n]*\]\s*)?mod tests\s*[\{;]", body)
        if marker:
            body = body[:marker.start()]
        # Exclude the entire feature-only if block, as well as gated
        # fields, initializers and the external native test module.
        body = re.sub(r'(?m)^(?P<indent>[ \t]*)#\[cfg\(feature\s*=\s*"ui-tests"\)\]\n'
                      r'(?:(?P=indent)#\[path.*?\]\n)?'
                      r'(?:(?P=indent)if [^\n]*\{\n(?:[^\n]*\n)*?(?P=indent)\}\n|[^\n]*\n)',
                      "\n", body)
        dst.write_text(body)
    data = json.loads(subprocess.check_output(
        [str(tool), "--no-ignore", "--output", "json", str(work / "src")]))
counts = {lang: rec["code"] for lang, rec in data.items() if lang != "Total"}
total = sum(counts.values())
share = round(100 * counts["Rust"] / total, 3)
result = {"tool": subprocess.check_output([str(tool), "--version"], text=True).strip(),
          "scope": "src, excluding unit tests, UI fixtures, examples and build tools",
          "code": counts, "total": total, "rustPercent": share, "passed": share >= 60}
(reports / "languages.json").write_text(json.dumps(result, ensure_ascii=False, indent=2))
print(json.dumps(result, ensure_ascii=False))
if not result["passed"]:
    raise SystemExit("Rust percentage is below 60%")
