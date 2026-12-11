#!/usr/bin/env bash
# SPEC-022: build phát hành — ký theo secret hiện có, thiếu thì rơi về bản chưa ký (không làm build thất bại, AC-022-20).
# Bí mật chỉ đến qua env của step (APPLE_*, AZURE_*, TAURI_SIGNING_*); script này không in ra biến nào.
# Đặt file $RUNNER_TEMP/unsigned-os khi bộ cài chưa ký/notarize OS (post-build.sh đọc để thêm hậu tố -unsigned).
# Usage: build-signed.sh <macos|windows|linux> <triple> <llama-platform> <platform> <version>
set -euo pipefail
OS="${1:?os}"; TRIPLE="${2:?triple}"; LLAMA="${3:?llama}"; PLATFORM="${4:?platform}"; VERSION="${5:?version}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
HERE="$ROOT/scripts/release"
cd "$ROOT"
TMP="${RUNNER_TEMP:?RUNNER_TEMP chưa đặt}"
rm -f "$TMP/unsigned-os"

# SPEC-056: gói cập nhật chỉ khi có khoá riêng updater (secret TAURI_SIGNING_PRIVATE_KEY) VÀ khoá công khai trong tauri.conf.json.
# Thiếu khoá riêng => build vẫn thành công, không tạo gói cập nhật (job release đánh dấu prerelease).
UPDATER=false
if node "$HERE/signing.mjs" --is-signed tauri_updater; then
  if node -e 'process.exit((JSON.parse(require("fs").readFileSync("src-tauri/tauri.conf.json","utf8")).plugins?.updater?.pubkey||"").trim()?0:1)'; then
    UPDATER=true
  else
    echo "✗ có TAURI_SIGNING_PRIVATE_KEY nhưng plugins.updater.pubkey trong tauri.conf.json trống: không ký được" >&2
    exit 1
  fi
fi
echo "updater=$UPDATER" >> "${GITHUB_OUTPUT:-/dev/null}"

case "$OS" in
  linux)
    bash "$HERE/build-bundle.sh" linux "$TRIPLE" "$LLAMA" appimage,deb "$UPDATER"
    ;;
  windows)
    # Ký sidecar + DLL (đầu vào), Tauri ký file chính + bộ cài qua bundle.windows.signCommand (AC-022-18).
    bash scripts/fetch-llama.sh "$LLAMA"
    node scripts/release/vcrt.mjs "$(case "$TRIPLE" in aarch64-*) echo arm64;; *) echo x64;; esac)" # app-local VC++ runtime
    node scripts/sidecar-config.mjs windows "$TRIPLE"
    EXTRA=()
    if node "$HERE/signing.mjs" --is-signed windows_authenticode; then
      mapfile -t TO_SIGN < <(ls src-tauri/binaries/llama/*.exe src-tauri/binaries/llama/*.dll)
      bash "$HERE/sign-windows.sh" "${TO_SIGN[@]}"
      # Tauri chạy trong src-tauri → dùng đường dẫn tuyệt đối + bash của Git (không phải WSL bash.exe).
      SIGN_SH="$(cygpath -m "$HERE/sign-windows.sh")"
      EXTRA=(--config "{\"bundle\":{\"windows\":{\"signCommand\":{\"cmd\":\"C:/Program Files/Git/bin/bash.exe\",\"args\":[\"$SIGN_SH\",\"%1\"]}}}}")
    else
      echo unsigned > "$TMP/unsigned-os"
    fi
    # SPEC-056 AC-056-44: Windows chỉ NSIS.
    WIN_BUNDLES="$(node "$HERE/bundle-targets.mjs" "$VERSION")"
    pnpm tauri build --target "$TRIPLE" --bundles "$WIN_BUNDLES" \
      --config src-tauri/tauri.sidecar.conf.json \
      --config "{\"bundle\":{\"createUpdaterArtifacts\":$UPDATER}}" ${EXTRA[@]+"${EXTRA[@]}"}
    ;;
  macos)
    if node "$HERE/signing.mjs" --is-signed apple_sign && node "$HERE/signing.mjs" --is-signed apple_notarize; then
      bash "$HERE/build-bundle.sh" macos "$TRIPLE" "$LLAMA" app false
      BUNDLE="$ROOT/target/$TRIPLE/release/bundle"
      ARCH="aarch64"; [ "$TRIPLE" = "x86_64-apple-darwin" ] && ARCH="x64"
      APP="$(ls -d "$BUNDLE"/macos/*.app | head -1)"
      # sign-macos.sh: ký mọi Mach-O → .app → notarize + staple → dựng .dmg → ký/notarize/staple dmg (AC-022-14..17).
      bash "$HERE/sign-macos.sh" "$APP" "$BUNDLE/dmg" "FlashTransAI_${VERSION}_${ARCH}.dmg"
      cp "$BUNDLE/dmg/FlashTransAI.app.tar.gz" "$BUNDLE/macos/FlashTransAI.app.tar.gz"
      rm "$BUNDLE/dmg/FlashTransAI.app.tar.gz"
      if [ "$UPDATER" = true ]; then pnpm tauri signer sign "$BUNDLE/macos/FlashTransAI.app.tar.gz"; fi
    else
      echo unsigned > "$TMP/unsigned-os"
      # SPEC-056 AC-056-46: ký ad-hoc (không notarize). Không bật hardened runtime: thư viện đi kèm cũng chỉ ký ad-hoc
      # nên library validation sẽ chặn dlopen.
      export TAURI_EXTRA_CONFIG='{"bundle":{"macOS":{"signingIdentity":"-","hardenedRuntime":false}}}'
      bash "$HERE/build-bundle.sh" macos "$TRIPLE" "$LLAMA" app,dmg "$UPDATER"
      # Tauri writes a zlib (UDZO) image; LZMA (ULMO, macOS 10.15+) is ~30 % smaller and keeps the
      # installer under NFR-022-01.
      for DMG in "$ROOT/target/$TRIPLE/release/bundle/dmg/"*.dmg; do
        hdiutil convert "$DMG" -format ULMO -o "$DMG.ulmo.dmg" >/dev/null
        mv -f "$DMG.ulmo.dmg" "$DMG"
      done
    fi
    ;;
  *) echo "os không hợp lệ: $OS" >&2; exit 2 ;;
esac
