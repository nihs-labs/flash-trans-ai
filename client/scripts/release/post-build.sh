#!/usr/bin/env bash
# SPEC-022 AC-022-09..13, 22, 23; SPEC-056 AC-056-20, 46: sau khi build — giải nén/cài gói vào thư mục tạm, kiểm nội dung + phụ thuộc +
# kích thước, chạy `llama-server --version` (≤ 10 s), đổi tên theo chuẩn vào dist/<platform>/.
# Usage: post-build.sh <macos|windows|linux> <target-triple> <platform> <version> <unsigned:true|false>
set -euo pipefail
OS="${1:?os}"; TRIPLE="${2:?triple}"; PLATFORM="${3:?platform}"; VERSION="${4:?version}"; UNSIGNED="${5:-true}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
HERE="$ROOT/scripts/release"
BUNDLE="$ROOT/target/$TRIPLE/release/bundle"
DIST="${DIST_DIR:-$ROOT/dist}/$PLATFORM"
UNPACK="$(mktemp -d)"
MNT=""
cleanup() {
  [ -n "$MNT" ] && hdiutil detach "$MNT" -force >/dev/null 2>&1 || true
  rm -rf "$UNPACK"
}
trap cleanup EXIT
mkdir -p "$DIST"

# Progress marker with a timestamp, so a failure or a hang shows which phase it reached.
phase() { echo "== [$(date -u +%H:%M:%S)] $*"; }

smoke() { # AC-022-13: chạy llama-server --version, ≤ 10 s
  local bin="$1"; shift
  if command -v timeout >/dev/null; then timeout 10 "$@" "$bin" --version
  elif command -v gtimeout >/dev/null; then gtimeout 10 "$@" "$bin" --version
  else perl -e 'alarm 10; exec @ARGV' -- "$@" "$bin" --version; fi
}

# SPEC-056 AC-056-46: chạy chính app với --self-check (in `FlashTransAI <version> <arch>`, thoát 0, ≤ 30 s, không cửa sổ).
# Đầu ra phải khớp phiên bản tag. $@ = (tiền tố lệnh…) <file thực thi>.
selfcheck() {
  # Kết quả = mã thoát (exe Windows GUI có thể mất stdout) + tệp kết quả do app ghi (AC-056-46).
  local f out rc native
  f="$(mktemp "${TMPDIR:-/tmp}/selfcheck.XXXXXX")"
  native="$f"; command -v cygpath >/dev/null && native="$(cygpath -w "$f")"
  set +e
  if command -v timeout >/dev/null; then timeout 30 "$@" --self-check "$native"
  elif command -v gtimeout >/dev/null; then gtimeout 30 "$@" --self-check "$native"
  else perl -e 'alarm 30; exec @ARGV' -- "$@" --self-check "$native"; fi
  rc=$?
  set -e
  [ "$rc" -eq 0 ] || { echo "✗ --self-check thoát $rc (≠ 0): $*" >&2; exit 1; }
  out="$(cat "$f")"; rm -f "$f"
  echo "self-check: $out"
  case "$out" in
    "FlashTransAI $VERSION "*) ;;
    *) echo "✗ tệp kết quả --self-check không khớp phiên bản $VERSION: $out" >&2; exit 1 ;;
  esac
}

# SPEC-027 AC-027-20: the packaged llama-server also starts through the sandbox backend
# (exit 0 within 10 s). `CI` is set in the workflow, so the test fails (not skips) when
# the sandbox is not available; Windows grants loopback to its test profile itself.
# --release --target reuses the release build of this job instead of compiling everything again in debug.
sandbox_smoke() {
  ( cd "$ROOT" && CI="${CI:-true}" FLASHTRANS_LLAMA_SERVER="$1" cargo test --release --target "$TRIPLE" -p flashtrans-ai --features test-probe --test sandbox_probe ac_027_20 -- --ignored )
}

# SPEC-057: gói MSIX (Microsoft Store) đóng từ CHÍNH cây NSIS đã cài ($1) rồi kiểm trên runner Windows (AC-057-05..29).
# Gói + .sha256 (+ báo cáo WACK) vào ${STORE_DIR:-dist-store}; chứng chỉ thử / bản sao đã ký không bao giờ ở đó.
# MSIX_DRY_RUN=1 (job dry-run): gói kiểm chưa ký đặt tên -dryrun. MSIX=0 tắt (máy dev không có Windows SDK).
msix_build_and_check() {
  local app="$1" plan store file kind mver check=""
  plan="$(node "$HERE/msix-plan.mjs" "$VERSION" ${MSIX_DRY_RUN:+--dry-run})"
  file="$(printf '%s\n' "$plan" | sed -n 's/^file=//p')"
  kind="$(printf '%s\n' "$plan" | sed -n 's/^kind=//p')"
  mver="$(printf '%s\n' "$plan" | sed -n 's/^msix_version=//p')"
  printf '%s\n' "$plan" | sed -n 's/^summary=//p' | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
  case "$VERSION" in *-*) check="--check" ;; esac
  store="${STORE_DIR:-$ROOT/dist-store}"; mkdir -p "$store"
  node "$HERE/make-msix.mjs" --version "$VERSION" $check --nsis-dir "$app" --out "$store/$file" --stage "$UNPACK/msix-stage"
  node "$HERE/inspect-bundle.mjs" windows-msix "$UNPACK/msix-stage" --installer "$store/$file"
  ( cd "$store" && sha256sum "$file" > "$file.sha256" )
  pwsh -NoProfile -File "$HERE/msix-smoke.ps1" \
    -Msix "$(cygpath -w "$store/$file")" -MsixVersion "$mver" -Version "$VERSION" \
    -Identity "$(cygpath -w "$ROOT/src-tauri/windows/store/identity.json")" \
    -NsisDir "$(cygpath -w "$app")" -Fixture "$(cygpath -w "$ROOT/tests/fixtures/tiny-vocab.gguf")" \
    -ReportDir "$(cygpath -w "$store")"
  echo "msix: $kind $file ($mver)"
}

case "$OS" in
  macos)
    APP="$(ls -d "$BUNDLE"/macos/*.app | head -1)"
    INSTALLERS=("$BUNDLE"/dmg/*.dmg)
    node "$HERE/inspect-bundle.mjs" macos "$APP" --installer "${INSTALLERS[@]}"
    # AC-056-46: chữ ký ad-hoc (không notarize), đúng kiến trúc, khởi động được.
    MAIN="$(find "$APP/Contents/MacOS" -maxdepth 1 -type f -name 'flashtrans-ai*' | head -1)"
    WANT_ARCH=arm64; [ "$TRIPLE" = "x86_64-apple-darwin" ] && WANT_ARCH=x86_64
    if [ "$UNSIGNED" = true ]; then
      codesign -dv --verbose=2 "$APP" 2>&1 | tee "$UNPACK/codesign.txt"
      grep -q 'Signature=adhoc' "$UNPACK/codesign.txt" || { echo "✗ bản macOS chưa notarize phải mang chữ ký ad-hoc (AC-056-46)" >&2; exit 1; }
    fi
    # Chạy app từ chính file .dmg (gắn tạm, chỉ đọc): đúng thứ người dùng mở.
    if [ "$WANT_ARCH" = "arm64" ] || [ "$(uname -m)" = "x86_64" ]; then
      DMG="$(ls "$BUNDLE"/dmg/*.dmg | head -1)"; MNT="$UNPACK/dmg-mount"; mkdir -p "$MNT"
      hdiutil attach -nobrowse -readonly -noverify -mountpoint "$MNT" "$DMG" >/dev/null
      DMGMAIN="$(find "$MNT"/*.app/Contents/MacOS -maxdepth 1 -type f -name 'flashtrans-ai*' | head -1)"
      [ -n "$DMGMAIN" ] || { echo "✗ không thấy app trong .dmg" >&2; exit 1; }
      # AC-022-70: the .dmg Tauri built (unsigned path) carries its window layout (background + Finder .DS_Store) and the
      # Applications link. The signed path makes its .dmg with hdiutil in sign-macos.sh (no layout yet, spec §4.14 note).
      [ "$(readlink "$MNT/Applications")" = "/Applications" ] || { echo "✗ .dmg thiếu liên kết Applications (AC-022-70)" >&2; exit 1; }
      if [ "$UNSIGNED" = true ]; then
        [ -f "$MNT/.background/background.tiff" ] || { echo "✗ .dmg thiếu ảnh nền .background/background.tiff (AC-022-70)" >&2; exit 1; }
        [ -f "$MNT/.DS_Store" ] || { echo "✗ .dmg thiếu .DS_Store (bố cục cửa sổ chưa được ghi, AC-022-70)" >&2; exit 1; }
      fi
      selfcheck "$DMGMAIN"
      hdiutil detach "$MNT" >/dev/null; MNT=""
    fi
    [ "$(lipo -archs "$MAIN")" = "$WANT_ARCH" ] || { echo "✗ lipo -archs = $(lipo -archs "$MAIN"), cần $WANT_ARCH" >&2; exit 1; }
    if [ "$WANT_ARCH" = "arm64" ]; then
      selfcheck "$MAIN"
    elif [ "$(uname -m)" = "x86_64" ]; then
      selfcheck "$MAIN"
    elif arch -x86_64 /usr/bin/true 2>/dev/null; then
      selfcheck arch -x86_64 "$MAIN"
    else
      echo "x64 run check skipped (không có runner Intel / Rosetta): kiểm tay theo checklist AC-056-60" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
    fi
    # x86_64 build chéo trên runner arm64 chạy qua Rosetta 2.
    if [ "$TRIPLE" = "x86_64-apple-darwin" ]; then
      smoke "$APP/Contents/MacOS/llama-server" arch -x86_64
    else
      smoke "$APP/Contents/MacOS/llama-server"
      sandbox_smoke "$APP/Contents/MacOS/llama-server"
    fi
    ;;
  linux)
    DEB="$(ls "$BUNDLE"/deb/*.deb | head -1)"; APPIMG="$(ls "$BUNDLE"/appimage/*.AppImage | head -1)"
    dpkg-deb -x "$DEB" "$UNPACK/deb"
    ( cd "$UNPACK" && "$APPIMG" --appimage-extract >/dev/null && mv squashfs-root appimage )
    node "$HERE/inspect-bundle.mjs" linux "$UNPACK/deb" --installer "$DEB" "$APPIMG"
    node "$HERE/inspect-bundle.mjs" linux "$UNPACK/appimage"
    selfcheck "$UNPACK/deb/usr/bin/flashtrans-ai"
    APPIMAGE_EXTRACT_AND_RUN=1 selfcheck "$APPIMG"
    smoke "$UNPACK/deb/usr/bin/llama-server"
    sandbox_smoke "$UNPACK/deb/usr/bin/llama-server"
    ;;
  windows)
    SETUP="$(ls "$BUNDLE"/nsis/*-setup.exe | head -1)"
    # NSIS im lặng vào thư mục tạm (cài cho người dùng hiện tại, không cần admin).
    phase "NSIS silent install"
    # MSYS_NO_PATHCONV: Git Bash would turn `/S` and `/D=…` into paths, and the installer would open its window
    # and wait for a click. The time limit stops a hang instead of burning the whole job.
    MSYS_NO_PATHCONV=1 timeout 600 "$SETUP" /S "/D=$(cygpath -w "$UNPACK/app")"
    phase "inspect"
    node "$HERE/inspect-bundle.mjs" windows "$UNPACK/app" --installer "$SETUP"
    # AC-056-46: bộ cài NSIS đã cài im lặng; chạy chính app đã cài với --self-check.
    WINEXE="$(find "$UNPACK/app" -maxdepth 1 -type f \( -iname 'flashtrans-ai.exe' -o -iname 'FlashTransAI.exe' \) | head -1)"
    [ -n "$WINEXE" ] || { echo "✗ không thấy file thực thi chính sau khi cài NSIS" >&2; exit 1; }
    phase "self-check"
    selfcheck "$WINEXE"
    phase "llama-server --version"
    smoke "$UNPACK/app/llama-server.exe"
    phase "sandbox test (cargo test --release)"
    sandbox_smoke "$UNPACK/app/llama-server.exe"
    phase "MSIX build and check (SPEC-057)"
    if [ "${MSIX:-1}" = "1" ]; then msix_build_and_check "$UNPACK/app"; fi
    phase "windows checks done"
    ;;
  *) echo "os không hợp lệ: $OS" >&2; exit 2 ;;
esac

# Gom file phát hành (bộ cài + gói cập nhật + .sig) rồi đổi tên chuẩn.
case "$OS" in
  macos)   cp "$BUNDLE"/dmg/*.dmg "$DIST/"; cp "$BUNDLE"/macos/*.app.tar.gz* "$DIST/" 2>/dev/null || true ;;
  linux)   cp "$BUNDLE"/deb/*.deb "$BUNDLE"/appimage/*.AppImage* "$DIST/" ;;
  windows) cp "$BUNDLE"/nsis/*-setup.exe* "$DIST/" ;;
esac
node "$HERE/rename-artifacts.mjs" "$VERSION" "$PLATFORM" "$DIST" "$UNSIGNED"
ls -l "$DIST"
