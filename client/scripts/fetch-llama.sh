#!/usr/bin/env bash
# Downloads the pinned llama.cpp `llama-server` (CPU build) for this platform
# into src-tauri/binaries/llama/ and verifies its SHA-256 (SPEC-004).
# Usage: scripts/fetch-llama.sh [macos-arm64|macos-x64|ubuntu-x64|win-cpu-x64]
set -euo pipefail

VERSION="b12551"
sha_for() {
  case "$1" in
    macos-arm64) echo "c8d2c2850a55c1ec8f4ae24aeae0c8f68bc7666d49320797e5d3edbdc6159f73" ;;
    macos-x64) echo "5801fa18ff7749a39a6c833b34725a2150fea88085be3fc89b3e0e94d071d993" ;;
    ubuntu-x64) echo "dc171df9f533d4140959ca1a708ccfb8f30120346a1e6fd2236774f0eb509022" ;;
    win-cpu-x64) echo "1dc4f477ea0dc073e1c07748d44e06d492bc0d4a6adf693d1b3ab252e92f96a7" ;;
    *) echo "" ;;
  esac
}

detect() {
  case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) echo macos-arm64 ;;
    Darwin-x86_64) echo macos-x64 ;;
    Linux-x86_64) echo ubuntu-x64 ;;
    MINGW*|MSYS*|CYGWIN*) echo win-cpu-x64 ;;
    *) echo "unsupported platform: $(uname -s)-$(uname -m)" >&2; exit 1 ;;
  esac
}

PLATFORM="${1:-$(detect)}"
EXPECTED="$(sha_for "$PLATFORM")"
[ -n "$EXPECTED" ] || { echo "unknown platform $PLATFORM" >&2; exit 1; }
EXT="tar.gz"; [ "$PLATFORM" = "win-cpu-x64" ] && EXT="zip"
FILE="llama-${VERSION}-bin-${PLATFORM}.${EXT}"
URL="https://github.com/ggml-org/llama.cpp/releases/download/${VERSION}/${FILE}"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/src-tauri/binaries/llama"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

echo "→ $URL"
curl -fL --retry 3 -o "$TMP/$FILE" "$URL"
if command -v sha256sum >/dev/null; then
  ACTUAL="$(sha256sum "$TMP/$FILE" | cut -d' ' -f1)"
else
  ACTUAL="$(shasum -a 256 "$TMP/$FILE" | cut -d' ' -f1)"
fi
[ "$ACTUAL" = "$EXPECTED" ] || { echo "sha256 mismatch: $ACTUAL" >&2; exit 1; }

mkdir -p "$TMP/x"
if [ "$EXT" = "zip" ]; then unzip -q "$TMP/$FILE" -d "$TMP/x"; else tar -xzf "$TMP/$FILE" -C "$TMP/x"; fi

rm -rf "$OUT"; mkdir -p "$OUT"
# llama-server plus the shared libraries it loads (ggml backends, libllama).
find "$TMP/x" -type f \( -name 'llama-server' -o -name 'llama-server.exe' \
  -o -name '*.dylib' -o -name '*.so' -o -name '*.so.*' -o -name '*.dll' \) \
  -exec cp -P {} "$OUT/" \;
# Keep dylib/so symlinks too.
find "$TMP/x" -type l \( -name '*.dylib' -o -name '*.so*' \) -exec cp -P {} "$OUT/" \;
# Drop the libraries of the other llama.cpp tools (bench, cli, quantize…).
find "$OUT" -name 'libllama-*-impl.*' ! -name 'libllama-server-impl.*' -delete
find "$TMP/x" -name 'LICENSE*' -exec cp {} "$OUT/LICENSE-llama.cpp" \; -quit
chmod +x "$OUT"/llama-server* 2>/dev/null || true
echo "✓ llama.cpp $VERSION ($PLATFORM) → $OUT"
du -sh "$OUT"
