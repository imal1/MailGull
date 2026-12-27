#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR="$PWD/target"
# Keep local account names out of Rust file!() strings in the app.
CARGO_ENCODED_RUSTFLAGS="$(python3 scripts/release_flags.py)"
export CARGO_ENCODED_RUSTFLAGS
cargo build --locked --release --bin mailgull
python3 scripts/notices.py
app="$PWD/dist/MailGull.app"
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
import json,sys
app=Path(sys.argv[1])
files={str(x.relative_to(app)):x.stat().st_size for x in app.rglob('*') if x.is_file()}
size=sum(files.values())
print(files, 'total bytes',size)
Path('reports/package.json').write_text(json.dumps(dict(bytes=size,limit=10000000,files=files,passed=size<=10000000),indent=2))
if size>10000000: sys.exit('signed bundle exceeds 10,000,000 bytes')
PY
