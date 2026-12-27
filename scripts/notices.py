#!/usr/bin/env python3
"""Collect upstream notices for the release platform. Share identical license texts."""
from pathlib import Path
import json
import os
import re
import subprocess

root = Path(__file__).resolve().parents[1]
os.chdir(root)
target = "aarch64-apple-darwin"
output = root / "target" / "ThirdPartyNotices.txt"
env = dict(os.environ, CARGO_NET_OFFLINE="true")


def cargo(*args):
    return subprocess.check_output(["cargo", *args], text=True, env=env)


tree = cargo("tree", "--locked", "--target", target, "--edges", "normal", "--prefix", "none",
             "--format", "{p}")
used = set(re.findall(r"^(\S+) v(\S+)", tree, re.M))
used = {key for key in used if key[0] != "mailgull"}
meta = json.loads(cargo("metadata", "--locked", "--filter-platform", target, "--format-version", "1"))
items = {}
texts = {}
missing = []
for pkg in sorted(meta["packages"], key=lambda pkg: (pkg["name"], pkg["version"])):
    key = pkg["name"], pkg["version"]
    if key not in used:
        continue
    path = Path(pkg["manifest_path"]).parent
    entries = []
    for file in sorted(path.iterdir()):
        if (file.is_symlink() or not file.is_file() or
                not file.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE"))):
            continue
        body = file.read_text(encoding="utf-8-sig", errors="replace").strip()
        if body:
            number = texts.setdefault(body, len(texts)+1)
            entries.append(f"{file.name} [{number}]")
    if not entries:
        missing.append(key[0])
    name = " ".join(key)
    fields = [name, pkg.get("license") or pkg.get("license_file"), pkg.get("repository"),
              ", ".join(entries)]
    if not entries:
        fields.extend(pkg.get("authors") or [])
    items[key] = "\n  ".join(value for value in fields if value)
if set(items) != used:
    raise SystemExit(f"Missing package metadata for {used - set(items)}")
header = ("MailGull\nThird-party notices for the macOS arm64 application\n"
          "Package license expressions and supplied notices follow. "
          "Bracketed numbers refer to the verbatim license texts below.\n\n")
content = header + "\n\n".join(items.values()) + "\n"
for body, n in texts.items():
    content += f"\n{'='*64}\n[{n}]\n\n{body}\n"
output.write_text(content)
print(f"{len(items)} packages, {len(texts)} unique texts, {output.stat().st_size} bytes.")
if missing:
    print("No top-level license file in crate archive:", ", ".join(missing))
