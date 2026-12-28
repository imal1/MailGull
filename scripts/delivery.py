#!/usr/bin/env python3
"""Archive only the source and reviewed synthetic QA evidence."""
from pathlib import Path
import hashlib
import json
import os
import zipfile

root = Path(__file__).resolve().parents[1]
os.chdir(root)
dist = Path("dist")
dist.mkdir(exist_ok=True)
evidence = Path("reports")
index = json.loads((evidence / "verification.json").read_text())
steps = {item["name"] for item in index if item["exit"] == 0}
source = [Path(item) for item in (
    "Cargo.toml", "Cargo.lock", "build.rs", "rust-toolchain.toml", ".gitignore",
    ".github/workflows/quality.yml", ".cargo/config.toml", "resources/Info.plist", "README.md", "VALIDATION.md")]
for folder, suffixes in (("src", (".rs",".m",".sql")), ("tests", (".rs",".m",".py")), ("examples", (".rs",)),
                         ("scripts", (".py",".swift",".sh"))):
    source.extend(p for p in Path(folder).rglob("*") if p.suffix in suffixes)
reports = ["acceptance","benchmarks","comparison","engine","environment","gpu-varied","gpu-input","new-file","paired-files","languages","offscreen-1",
           "offscreen-2","offscreen-3","offscreen-runs","package","install","tests","visual","protocols","mail-imap","mail-pop3"]
if "reports/before-prefetch.json" in Path("VALIDATION.md").read_text():
    reports += ["before-prefetch"]
if "reports/observed-load.json" in Path("VALIDATION.md").read_text():
    reports += ["observed-load"]
if "mail-writes" in steps:
    reports += ["wal-imap","wal-pop3","wal-benchmarks"]
if "greenmail" in steps:
    reports += ["greenmail"]
if "metal" in steps:
    reports += ["metal","instrumented"]
if "webkit" in steps:
    reports += ["webkit"]
if "model-list" in steps:
    reports += ["local-models"]
view = json.loads((evidence / "visual.json").read_text())
qa = [evidence / (name+".json") for name in reports]
qa += [evidence / "screens" / (name+".png") for name in view["frames"]]
qa += [Path("VALIDATION.md"), Path("README.md"),evidence / "bundle-du.txt",evidence/"bundle-bytes.txt"]
archives = [dist/"MailGull-arm64.zip"]
for name, files in (("source", source), ("verification", qa)):
    path = dist / ("MailGull-" + name + ".zip")
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for src in sorted(files):
            if not src.is_file() or src.is_symlink() or not src.resolve().is_relative_to(root):
                raise SystemExit(f"Invalid archive entry {src}")
            archive.write(src, Path("MailGull")/src)
    with zipfile.ZipFile(path) as archive:
        if archive.testzip() or len(archive.namelist()) != len(files):
            raise SystemExit("ZIP integrity check failed")
    archives.append(path)
checksums = {path.name:hashlib.sha256(path.read_bytes()).hexdigest() for path in archives}
(dist/"SHA256SUMS").write_text("".join(f"{checksum}  {name}\n" for name,checksum in checksums.items()))
print("Local ZIP verification complete.")
