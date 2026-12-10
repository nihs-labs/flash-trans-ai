#!/usr/bin/env bash
# Ký lại bản build dev macOS (ad-hoc, không cần chứng chỉ) với designated
# requirement chỉ theo bundle id. macOS (TCC) gắn quyền Ghi màn hình với
# designated requirement của app; bản ad-hoc mặc định dùng cdhash nên mỗi lần
# build lại là mất quyền. Với requirement `identifier "io.github.nihs-labs.flashtransai"` thì
# cấp quyền một lần là đủ cho mọi bản build dev sau. KHÔNG dùng cho bản phát hành.
#
# Bản dev dùng bundle id riêng `io.github.nihs-labs.flashtransai.dev` (chỉ trong Info.plist và
# chữ ký; thư mục dữ liệu của app vẫn theo `identifier` trong tauri.conf.json)
# để mục quyền của bản dev không lẫn với mục cũ đã gắn theo cdhash.
set -euo pipefail
APP="${1:-target/debug/bundle/macos/FlashTransAI.app}"
ID="io.github.nihs-labs.flashtransai.dev"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
[[ -d "$APP" ]] || { echo "không thấy $APP — chạy 'pnpm tauri build --debug --bundles app --no-sign' trước" >&2; exit 1; }
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $ID" "$APP/Contents/Info.plist"
codesign --force -s - --identifier "$ID" --options runtime \
  --entitlements "$HERE/src-tauri/entitlements.plist" \
  -r="designated => identifier \"$ID\"" "$APP"
codesign --verify --strict "$APP"
codesign -dr - "$APP" 2>&1 | tail -1
