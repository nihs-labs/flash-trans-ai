#!/usr/bin/env bash
# SPEC-022 AC-022-18: Authenticode SHA-256 + timestamp RFC 3161 cho từng file, rồi `signtool verify /pa /all`.
# Nhà cung cấp: Azure Trusted Signing (Q2, đề xuất; đổi nhà cung cấp chỉ cần sửa file này).
# Bí mật (AZURE_*) chỉ đến qua env của step. Thiếu khoá → thoát 3 (workflow coi là "chưa ký").
# Usage: sign-windows.sh <file>...
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
node "$HERE/signing.mjs" --is-signed windows_authenticode || exit 3

WORK="${RUNNER_TEMP:?RUNNER_TEMP chưa đặt}/ft-sign-win"
mkdir -p "$WORK"
DLIB_VERSION="1.0.60"   # ghim; kiểm lại khi chốt nhà cung cấp (Q2)
if [ ! -f "$WORK/dlib/Microsoft.Trusted.Signing.Client.$DLIB_VERSION/bin/x64/Azure.CodeSigning.Dlib.dll" ]; then
  nuget install Microsoft.Trusted.Signing.Client -Version "$DLIB_VERSION" -OutputDirectory "$WORK/dlib" -NonInteractive >/dev/null
fi
DLIB="$(cygpath -w "$WORK/dlib/Microsoft.Trusted.Signing.Client.$DLIB_VERSION/bin/x64/Azure.CodeSigning.Dlib.dll")"
META="$WORK/metadata.json"
printf '{"Endpoint":"%s","CodeSigningAccountName":"%s","CertificateProfileName":"%s"}' \
  "$AZURE_SIGNING_ENDPOINT" "$AZURE_SIGNING_ACCOUNT" "$AZURE_SIGNING_PROFILE" > "$META"
SIGNTOOL="$(ls -d "/c/Program Files (x86)/Windows Kits/10/bin/"*/x64/signtool.exe | sort -V | tail -1)"

for f in "$@"; do
  "$SIGNTOOL" sign /v /fd SHA256 /tr http://timestamp.acs.microsoft.com /td SHA256 \
    /dlib "$DLIB" /dmdf "$(cygpath -w "$META")" "$(cygpath -w "$f")"
  "$SIGNTOOL" verify /pa /all "$(cygpath -w "$f")"
done
