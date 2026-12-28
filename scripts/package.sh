#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR="$PWD/target"
# Keep local account names out of Rust file!() strings in the app.
CARGO_ENCODED_RUSTFLAGS="$(python3 scripts/release_flags.py)"
export CARGO_ENCODED_RUSTFLAGS
cargo build --locked --release --no-default-features --bin mailgull
python3 scripts/notices.py
mkdir -p dist reports
stage="$(mktemp -d "$PWD/dist/.package.XXXXXXXX")"
trap 'rm -rf "$stage"' EXIT
app="$stage/MailGull.app"
mkdir -p "$app/Contents/"{MacOS,Resources} reports
if [[ ! -f target/MailGull.icns || scripts/icon.swift -nt target/MailGull.icns ]]; then
    xcrun swift scripts/icon.swift target/MailGullCompact.iconset
    iconutil -c icns target/MailGullCompact.iconset -o target/MailGull.icns
fi
install -m 644 target/ThirdPartyNotices.txt "$app/Contents/Resources/ThirdPartyNotices.txt"
install -m 644 target/MailGull.icns "$app/Contents/Resources/MailGull.icns"
install -m 644 resources/Info.plist "$app/Contents/Info.plist"
install -m 755 target/release/mailgull "$app/Contents/MacOS/MailGull"
plutil -lint "$app/Contents/Info.plist"
test "$(lipo -archs "$app/Contents/MacOS/MailGull")" = arm64
codesign --force --sign "${MAILGULL_SIGN_IDENTITY:--}" --options runtime --timestamp=none "$app"
codesign --verify --strict --verbose=2 "$app"
python3 - "$app" <<'PY'
from pathlib import Path
import json,plistlib,subprocess,sys
app=Path(sys.argv[1])
info=plistlib.loads((app/"Contents/Info.plist").read_bytes())
metadata=json.loads(subprocess.check_output(["cargo","metadata","--locked","--offline","--no-deps","--format-version","1"]))
version=next(pkg["version"] for pkg in metadata["packages"] if pkg["name"]=="mailgull")
if info["CFBundleShortVersionString"]!=version or not info["CFBundleVersion"].isdigit():
    sys.exit("Inconsistent Cargo and app version")
if info["CFBundleIdentifier"]!="app.mailgull.mac" or info["CFBundleExecutable"]!="MailGull":
    sys.exit("Unexpected bundle identity")
files={str(x.relative_to(app)):x.stat().st_size for x in app.rglob('*') if x.is_file()}
size=sum(files.values())
print(files, 'total bytes',size)
Path('reports/package.json').write_text(json.dumps(dict(version=version,build=info["CFBundleVersion"],bytes=size,limit=10000000,files=files,passed=size<=10000000),indent=2))
if size>10000000: sys.exit('signed bundle exceeds 10,000,000 bytes')
PY
destination="$PWD/dist/MailGull.app"
if [[ -e "$destination" || -L "$destination" ]]; then
    [[ ! -L "$destination" && -d "$destination" ]] || { echo "Unexpected existing output" >&2; exit 1; }
    [[ "$(plutil -extract CFBundleIdentifier raw "$destination/Contents/Info.plist")" = app.mailgull.mac ]]
    mv "$destination" "$stage/previous.app"
fi
if ! mv "$app" "$destination"; then
    if [[ -d "$stage/previous.app" ]]; then mv "$stage/previous.app" "$destination"; fi
    exit 1
fi
