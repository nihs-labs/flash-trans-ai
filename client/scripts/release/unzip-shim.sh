#!/usr/bin/env bash
# Some GitHub Windows runner images have no `unzip` in Git Bash (scripts/fetch-llama.sh then fails with 127).
# When it is missing, put a small `unzip -q <zip> -d <dir>` stand-in built on 7-Zip (always on the runners) on PATH.
set -euo pipefail
if command -v unzip >/dev/null; then echo "unzip: $(command -v unzip)"; exit 0; fi
SEVEN="$(command -v 7z || true)"
[ -n "$SEVEN" ] || SEVEN="/c/Program Files/7-Zip/7z.exe"
[ -x "$SEVEN" ] || { echo "✗ no unzip and no 7-Zip on this runner" >&2; exit 1; }
DIR="${RUNNER_TEMP:?}/unzip-shim"
mkdir -p "$DIR"
cat > "$DIR/unzip" <<SHIM
#!/usr/bin/env bash
# unzip -q <zip> -d <dir>  →  7z x
set -euo pipefail
zip=""; dest="."
while [ \$# -gt 0 ]; do
  case "\$1" in
    -q) shift ;;
    -d) dest="\$2"; shift 2 ;;
    *) zip="\$1"; shift ;;
  esac
done
if command -v cygpath >/dev/null; then dest="\$(cygpath -w "\$dest")"; zip="\$(cygpath -w "\$zip")"; fi
"$SEVEN" x -y -bso0 -bsp0 "-o\$dest" "\$zip"
SHIM
chmod +x "$DIR/unzip"
echo "$DIR" >> "${GITHUB_PATH:?}"
echo "unzip: stand-in on 7-Zip at $DIR/unzip"
