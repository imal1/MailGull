#!/usr/bin/env python3
"""Verify the signed artifact after a local ZIP round trip in an isolated home."""
from pathlib import Path
import fcntl
import hashlib
import plistlib
import zipfile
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
    staged = temp / archive.name
    subprocess.run(["ditto", "-c", "-k", "--keepParent", "--norsrc", str(app), str(staged)],check=True)
    subprocess.run(["ditto","-x","-k",str(staged),str(temp)],check=True)
    copy = temp / app.name
    files = manifest(copy)
    allowed = {"Contents/MacOS/MailGull", "Contents/Info.plist", "Contents/Resources/MailGull.icns",
               "Contents/Resources/ThirdPartyNotices.txt", "Contents/_CodeSignature/CodeResources"}
    with zipfile.ZipFile(staged) as zipped:
        entries = [item.filename for item in zipped.infolist() if not item.is_dir()]
        if sorted(entries) != sorted(f"MailGull.app/{name}" for name in allowed) or zipped.testzip():
            raise SystemExit("Unexpected ZIP payload")
    package = json.loads((reports / "package.json").read_text())
    info = plistlib.loads((copy / "Contents/Info.plist").read_bytes())
    if (set(files) != allowed or info["CFBundleShortVersionString"] != package["version"]
            or info["CFBundleVersion"] != package["build"] or not package["passed"]):
        raise SystemExit("Unexpected release files or version")
    subprocess.run(["codesign","--verify","--strict","--verbose=2",str(copy)],check=True)
    if files != manifest(app):
        raise SystemExit("ZIP changed the application")
    executable = copy / "Contents/MacOS/MailGull"
    contents = executable.read_bytes()
    if any(os.fsencode(p) in contents for p in (Path.home(),root) if p != p.parent):
        raise SystemExit("Release executable embeds a private build directory")
    if any(marker in contents for marker in (
        b"fixture@example.test", b"qa-responses.json", b"test-login-only", b"mailgull@example.test", b"synthetic.apps.googleusercontent.com", b"12345678-1111-2222-3333-444444444444",
        b"--self-check", b"--bench-ui", b"--bench-offscreen", b"--ui-test", b"MAILGULL_HOME",
        b"MAILGULL_BENCH_DB", b"qa-selection.json", b"MAILGULL_QA", b"reports/ui.json",
        b"mailgull:github-token", "GitHub 令牌".encode(), b"MailSearch", b"github_token", b"mx_client", b"mx_tenant",
        "产品设计周报 · 第 42 期".encode(), "客户端 JSON".encode(), "测试连接".encode(),
        "收发登录验证通过".encode(), "仅检查登录和收信权限".encode(),
        "私有仓库".encode(), "OAuth JSON".encode(), "基准数据库".encode()
    )):
        raise SystemExit("Release includes development settings, diagnostics or test data")
    signature = subprocess.run(["codesign","-dv","--verbose=2",str(copy)],check=True,
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT,text=True).stdout
    if "Identifier=app.mailgull.mac" not in signature or "runtime)" not in signature:
        raise SystemExit("Wrong identifier or missing hardened runtime")
    minimum = next(line.split()[-1] for line in subprocess.check_output(
        ["otool","-l",str(executable)],text=True).splitlines() if line.strip().startswith("minos "))
    if minimum != info["LSMinimumSystemVersion"]:
        raise SystemExit(f"Deployment target mismatch: {minimum}")
    architecture = subprocess.check_output(["lipo","-archs",str(executable)],text=True).strip()
    if architecture != "arm64":
        raise SystemExit("Unexpected architecture")
    libs = [s.strip().split(" (compatibility")[0] for s in subprocess.check_output(
        ["otool", "-L", str(executable)],text=True).splitlines()[1:]]
    if not libs or any(not lib.startswith(("/System/Library/","/usr/lib/")) for lib in libs):
        raise SystemExit("Package is not self-contained")
    sqlite = "3.54.1"
    if any("libsqlite3" in lib for lib in libs) or sqlite.encode()+b"\0" not in contents:
        raise SystemExit("Expected the reviewed bundled SQLite version")
    if not any("CoreText.framework" in lib for lib in libs):
        raise SystemExit("Release executable does not link CoreText (missing font-kit)")
    home = temp / "isolated"
    home.mkdir(mode=0o700)
    # Keep the release executable away from user accounts even if a flag regresses.
    base = home / "Library/Application Support/MailGull"
    base.mkdir(mode=0o700, parents=True)
    override = temp / "development-home"
    override.mkdir(mode=0o700)
    env = dict(os.environ, HOME=str(home), CFFIXED_USER_HOME=str(home), MAILGULL_HOME=str(override))
    retired = ["--demo", "--self-check", "--bench-ui", "--bench-offscreen", "--ui-test"]
    with (base / "instance.lock").open("w+") as owner:
        fcntl.flock(owner, fcntl.LOCK_EX | fcntl.LOCK_NB)
        owner.write("prior owner")
        owner.flush()
        for flag in retired:
            result = subprocess.run([executable, flag], env=env, cwd=temp, timeout=15, capture_output=True)
            if result.returncode != 2 or "已停用".encode() not in result.stderr:
                raise SystemExit(f"Unexpected release option: {flag}")
        result = subprocess.run([executable], env=env, cwd=temp, timeout=15, capture_output=True)
        if result.returncode != 0 or "已在运行".encode() not in result.stderr:
            raise SystemExit("Release single-instance guard failed")
        owner.seek(0)
        if owner.read() != "prior owner" or any(override.iterdir()) or list(base.iterdir()) != [Path(owner.name)]:
            raise SystemExit("Release opened a mailbox or used a development override")
    diagnostic = {"status":"passed","rejected":retired,"instanceLock":True,"ignoresTestHome":True}
    staged.replace(archive)
    evidence = {"status":"passed","signing":"codesign --verify --strict", "package":str(app.relative_to(root)),
           "noBuildPaths":True,"noTestMailbox":True,"adhoc":"Signature=adhoc" in signature,"minimumOS":minimum,"runtime":True,
           "architecture":architecture, "archive":str(archive.relative_to(root)), "zipBytes":archive.stat().st_size,
           "sha256":digest(archive), "files":files,"version":package["version"],"build":package["build"],"productionOnly":True, "systemOnly":True,
           "libraries":libs,"sqlite":sqlite,"check":diagnostic}
    report.write_text(json.dumps(evidence, ensure_ascii=False, indent=2))
    (archive.parent / "SHA256SUMS").write_text(evidence["sha256"]+"  "+archive.name+"\n")
    print(json.dumps(diagnostic,ensure_ascii=False))
