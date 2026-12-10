#!/usr/bin/env bash
# SPEC-022 AC-022-14..17: ký Developer ID, notarize, staple, dựng .dmg + gói cập nhật cho macOS.
# Bí mật chỉ đến qua biến môi trường của step (APPLE_*); file khoá ghi dưới $RUNNER_TEMP và được
# workflow xoá ở step `if: always()` (AC-022-34). Thiếu khoá → thoát 3 (workflow coi là "chưa ký", không phải lỗi).
# Usage: sign-macos.sh <đường-dẫn-.app> <thư-mục-ra> <tên-dmg>
set -euo pipefail
APP="${1:?app}"; OUT="${2:?out dir}"; DMG_NAME="${3:?dmg name}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
node "$HERE/signing.mjs" --is-signed apple_sign || exit 3
node "$HERE/signing.mjs" --is-signed apple_notarize || exit 3

WORK="${RUNNER_TEMP:?RUNNER_TEMP chưa đặt}/ft-sign"
KEYCHAIN="$WORK/build.keychain-db"
CERT_P12="$WORK/cert.p12"
API_KEY_P8="$WORK/AuthKey.p8"
mkdir -p "$WORK"
KC_PASS="$(uuidgen)"

printf '%s' "$APPLE_CERTIFICATE" | base64 --decode > "$CERT_P12"
security create-keychain -p "$KC_PASS" "$KEYCHAIN"
security set-keychain-settings -lut 3600 "$KEYCHAIN"
security unlock-keychain -p "$KC_PASS" "$KEYCHAIN"
security import "$CERT_P12" -k "$KEYCHAIN" -P "$APPLE_CERTIFICATE_PASSWORD" -T /usr/bin/codesign
security set-key-partition-list -S apple-tool:,apple: -s -k "$KC_PASS" "$KEYCHAIN" >/dev/null
security list-keychains -d user -s "$KEYCHAIN" $(security list-keychains -d user | tr -d '"')
printf '%s' "$APPLE_API_KEY_P8" | base64 --decode > "$API_KEY_P8"

sign() { codesign --force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" --keychain "$KEYCHAIN" "$@"; }

# 1) Mọi Mach-O (dylib, llama-server, file thực thi chính) ký TRƯỚC, rồi mới ký .app (AC-022-14).
while IFS= read -r f; do
  if file -b "$f" | grep -q 'Mach-O'; then sign "$f"; fi
done < <(find "$APP" -type f ! -path '*/_CodeSignature/*')
sign "$APP"
codesign --verify --strict --deep --verbose=2 "$APP"
while IFS= read -r f; do
  if file -b "$f" | grep -q 'Mach-O'; then
    info="$(codesign -dvv "$f" 2>&1)"
    grep -q 'flags=.*runtime' <<<"$info" || { echo "thiếu hardened runtime: $f" >&2; exit 1; }
    grep -q '^Timestamp=' <<<"$info" || { echo "thiếu timestamp: $f" >&2; exit 1; }
  fi
done < <(find "$APP" -type f ! -path '*/_CodeSignature/*')

notarize() { # $1 = file; AC-022-15/17 (30 phút, in log JSON khi thất bại)
  local res
  res="$(xcrun notarytool submit "$1" --key "$API_KEY_P8" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" \
    --wait --timeout 30m --output-format json || true)"
  if ! node "$HERE/parse-notary.mjs" <<<"$res"; then
    local id; id="$(node -e 'try{console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id||"")}catch{}' <<<"$res")"
    [ -n "$id" ] && xcrun notarytool log "$id" --key "$API_KEY_P8" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" || true
    exit 1
  fi
}

ZIP="$WORK/app-notarize.zip"
ditto -c -k --keepParent "$APP" "$ZIP"
notarize "$ZIP"
xcrun stapler staple "$APP"
xcrun stapler validate "$APP"

# 2) Dựng .dmg từ .app đã staple, ký, notarize, staple.
mkdir -p "$OUT"
STAGE="$WORK/dmg-stage"; rm -rf "$STAGE"; mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"; ln -s /Applications "$STAGE/Applications"
hdiutil create -volname FlashTransAI -srcfolder "$STAGE" -ov -format UDZO "$OUT/$DMG_NAME"
sign "$OUT/$DMG_NAME"
notarize "$OUT/$DMG_NAME"
xcrun stapler staple "$OUT/$DMG_NAME"
xcrun stapler validate "$OUT/$DMG_NAME"
# AC-022-16
spctl -a -t open --context context:primary-signature -vv "$OUT/$DMG_NAME" 2>&1 | tee "$WORK/spctl.txt"
grep -q 'source=Notarized Developer ID' "$WORK/spctl.txt"

# 3) Gói cập nhật (.app.tar.gz) từ .app đã staple (AC-022-19 ký ở step sau bằng tauri signer).
COPYFILE_DISABLE=1 tar -czf "$OUT/FlashTransAI.app.tar.gz" -C "$(dirname "$APP")" "$(basename "$APP")"
echo "✓ macOS đã ký + notarize"
