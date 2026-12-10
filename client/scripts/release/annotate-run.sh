#!/usr/bin/env bash
# Runs a command, mirrors its output, and on failure in GitHub Actions adds the last 25 output lines (160 chars each: GitHub cuts an annotation at about 4 KB)
# as one error annotation. Annotations are readable without signing in, unlike job logs.
# Usage: bash scripts/release/annotate-run.sh <command> [args…]
set -uo pipefail
LOG="$(mktemp "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/annotate.XXXXXX")"
# Fail by itself before the job time limit (default 50 min), so the annotation still gets written.
TO=()
if command -v timeout >/dev/null; then TO=(timeout --kill-after=30 "${ANNOTATE_TIMEOUT:-3000}"); fi
${TO[@]+"${TO[@]}"} "$@" 2>&1 | tee "$LOG"
rc=${PIPESTATUS[0]}
if [ "$rc" -ne 0 ] && [ -n "${GITHUB_ACTIONS:-}" ]; then
  # Skip the per-file lines of makeappx so the real error stays in the 40 lines.
  msg="$(grep -v 'as a payload file' "$LOG" | tail -n 25 | cut -c1-160 | sed -e 's/%/%25/g' -e 's/\r/%0D/g' | awk 'BEGIN{ORS="%0A"} {print}')"
  echo "::error title=${2##*/} exited $rc::${msg}"
fi
rm -f "$LOG"
exit "$rc"
