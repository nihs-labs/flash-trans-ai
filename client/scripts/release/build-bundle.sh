#!/usr/bin/env bash
# SPEC-022: build + đóng gói một nền tảng (chưa ký OS). Dùng chung cho job dry-run và job build.
# Usage: scripts/release/build-bundle.sh <macos|windows|linux> <target-triple> <llama-platform> <bundles> [updater:true|false]
#   vd: build-bundle.sh macos aarch64-apple-darwin macos-arm64 app,dmg false
# Không đọc bí mật nào ngoài TAURI_SIGNING_PRIVATE_KEY(+_PASSWORD) mà chính Tauri cần khi updater=true.
set -euo pipefail
OS="${1:?os}"; TRIPLE="${2:?triple}"; LLAMA="${3:?llama platform}"; BUNDLES="${4:?bundles}"; UPDATER="${5:-false}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
# Tauri tự ký/notarize nếu thấy APPLE_*; việc ký do sign-macos.sh đảm nhiệm (đúng thứ tự Mach-O → .app).
unset APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD APPLE_SIGNING_IDENTITY APPLE_TEAM_ID APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_P8 APPLE_ID APPLE_PASSWORD

# linuxdeploy / appimagetool are AppImages themselves: run them without FUSE (not installed on CI runners).
if [ "$OS" = "linux" ]; then export APPIMAGE_EXTRACT_AND_RUN=1; fi
# SPEC-022 AC-022-69: Tauri skips the Finder AppleScript that lays out the .dmg window when CI is set;
# this variable keeps it (GitHub macOS runners have a GUI session).
if [ "$OS" = "macos" ]; then export TAURI_BUNDLER_DMG_IGNORE_CI=true; fi
bash scripts/fetch-llama.sh "$LLAMA"            # sai sha256 → dừng (spec §6.6)
# app-local VC++ runtime (ONNX Runtime + llama.cpp need it; clean Windows has none).
if [ "$OS" = "windows" ]; then node scripts/release/vcrt.mjs "$(case "$TRIPLE" in aarch64-*) echo arm64;; *) echo x64;; esac)"; fi
node scripts/sidecar-config.mjs "$OS" "$TRIPLE"
# TAURI_EXTRA_CONFIG (tuỳ chọn, JSON): cấu hình thêm, vd. ký ad-hoc macOS hoặc khoá updater tạm của dry-run.
EXTRA=()
if [ -n "${TAURI_EXTRA_CONFIG:-}" ]; then EXTRA=(--config "$TAURI_EXTRA_CONFIG"); fi
pnpm tauri build --target "$TRIPLE" --bundles "$BUNDLES" \
  --config src-tauri/tauri.sidecar.conf.json \
  --config "{\"bundle\":{\"createUpdaterArtifacts\":$UPDATER}}" ${EXTRA[@]+"${EXTRA[@]}"}
