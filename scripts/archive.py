#!/usr/bin/env python3
"""Verify the signed artifact after a local ZIP round trip in an isolated home."""
from pathlib import Path
import hashlib
import json
import os
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
os.chdir(root)
app = root / "dist/MailGull.app"
archive = root / "dist/MailGull-arm64.zip"
reports = root / "reports"
report = reports / "install.json"
report.unlink(missing_ok=True)
if not app.is_dir():
    raise SystemExit("Build the release package first")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def manifest(directory):
    items = {}
    for path in directory.rglob("*"):
        if path.is_symlink():
            raise SystemExit("Unexpected external link inside package")
        if path.is_file():
            items[str(path.relative_to(directory))] = digest(path)
    return items


with tempfile.TemporaryDirectory(dir=root / "target", prefix="roundtrip-") as check:
    temp = Path(check)
    zipfile = temp / archive.name
    subprocess.run(["ditto", "-c", "-k", "--keepParent", "--norsrc", str(app), str(zipfile)],check=True)
    subprocess.run(["ditto","-x","-k",str(zipfile),str(temp)],check=True)
    copy = temp / app.name
    subprocess.run(["codesign","--verify","--strict","--verbose=2",str(copy)],check=True)
    if manifest(copy) != manifest(app):
        raise SystemExit("ZIP changed the application")
    executable = copy / "Contents/MacOS/MailGull"
    contents = executable.read_bytes()
    if any(os.fsencode(p) in contents for p in (Path.home(),root) if p != p.parent):
        raise SystemExit("Release executable embeds a private build directory")
    if any(marker in contents for marker in (
        b"fixture@example.test", b"qa-responses.json", b"test-login-only", "产品设计周报 · 第 42 期".encode()
    )):
        raise SystemExit("Release includes synthetic mailbox data or the test bridge")
    signature = subprocess.run(["codesign","-dv","--verbose=2",str(copy)],check=True,
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT,text=True).stdout
    if "Identifier=app.mailgull.mac" not in signature or "runtime)" not in signature:
        raise SystemExit("Wrong identifier or missing hardened runtime")
    minimum = next(line.split()[-1] for line in subprocess.check_output(
        ["otool","-l",str(executable)],text=True).splitlines() if line.strip().startswith("minos "))
    architecture = subprocess.check_output(["lipo","-archs",str(executable)],text=True).strip()
    if architecture != "arm64":
        raise SystemExit("Unexpected architecture")
    libs = [s.strip().split(" (compatibility")[0] for s in subprocess.check_output(
        ["otool", "-L", str(executable)],text=True).splitlines()[1:]]
    if not libs or any(not lib.startswith(("/System/Library/","/usr/lib/")) for lib in libs):
        raise SystemExit("Package is not self-contained")
    if not any("CoreText.framework" in lib for lib in libs):
        raise SystemExit("Release executable does not link CoreText (missing font-kit)")
    home = temp / "isolated"
    home.mkdir(mode=0o700)
    retired = subprocess.run([executable, "--demo"], env=dict(os.environ, MAILGULL_HOME=str(home)),
                             cwd=temp, timeout=15, capture_output=True)
    if retired.returncode != 2 or any(home.iterdir()):
        raise SystemExit("Retired startup option opened a mailbox")
    raw = subprocess.check_output([str(executable),"--self-check"],text=True,env=dict(os.environ,
        MAILGULL_HOME=str(home)),cwd=temp,timeout=50)
    diagnostic = json.loads(raw.strip().splitlines()[-1])
    if (diagnostic["status"] != "passed" or len(diagnostic["checks"]) < 2
            or diagnostic.get("fonts", 0) <= 0 or diagnostic.get("glyphs", 0) <= 0):
        raise SystemExit("Release self-check did not pass")
    zipfile.replace(archive)
    evidence = {"status":"passed","signing":"codesign --verify --strict", "package":str(app.relative_to(root)),
           "noBuildPaths":True,"noTestMailbox":True,"adhoc":"Signature=adhoc" in signature,"minimumOS":minimum,"runtime":True,
           "architecture":architecture, "archive":str(archive.relative_to(root)), "zipBytes":archive.stat().st_size,
           "sha256":digest(archive), "files":manifest(copy), "systemOnly":True,
           "libraries":libs,"check":diagnostic}
    report.write_text(json.dumps(evidence, ensure_ascii=False, indent=2))
    (archive.parent / "SHA256SUMS").write_text(evidence["sha256"]+"  "+archive.name+"\n")
    print(json.dumps(diagnostic,ensure_ascii=False))
