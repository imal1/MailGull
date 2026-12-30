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
    "Cargo.toml", "Cargo.lock", "LICENSE", "build.rs", "rust-toolchain.toml", ".gitignore",
    ".github/workflows/quality.yml", ".cargo/config.toml", "resources/Info.plist", "README.md", "docs/DEVELOPMENT.md", "docs/VALIDATION.md")]
for folder, suffixes in (("resources/notices", (".txt", ".json")), ("src", (".rs",".m",".sql")), ("tests", (".rs",".m",".py",".swift")), ("examples", (".rs",)),
                         ("scripts", (".py",".swift",".sh"))):
    source.extend(p for p in Path(folder).rglob("*") if p.suffix in suffixes)
reports = ["acceptance","benchmarks","comparison","engine","environment","gpu-varied","gpu-input","new-file","paired-files","languages","offscreen-1",
           "offscreen-2","offscreen-3","offscreen-runs","package","install","startup","upgrade","tests","visual","protocols","mail-imap","mail-pop3"]
if "reports/before-prefetch.json" in Path("docs/VALIDATION.md").read_text():
    reports += ["before-prefetch"]
if "reports/observed-load.json" in Path("docs/VALIDATION.md").read_text():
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
qa += [Path("docs/VALIDATION.md"), Path("README.md"),evidence / "bundle-du.txt",evidence/"bundle-bytes.txt"]
# GitHub Release contains just the application ZIP and its checksum.
# Keep the reproducible source archive and QA evidence in the developer area.
archives = []
if (dist/"SHA256SUMS").read_text() != hashlib.sha256((dist/"MailGull-arm64.zip").read_bytes()).hexdigest()+"  MailGull-arm64.zip\n":
    raise SystemExit("Production archive digest mismatch")
for name, files in (("source", source), ("verification", qa)):
    path = evidence / ("MailGull-" + name + ".zip")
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
(evidence/"SHA256SUMS").write_text("".join(f"{checksum}  {name}\n" for name,checksum in checksums.items()))
print("Local ZIP verification complete.")
