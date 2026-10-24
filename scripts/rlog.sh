#!/usr/bin/env bash
# Run a command and keep its whole output in a text file next to the repository.
#
#   scripts/rlog.sh NAME COMMAND...
#   scripts/rlog.sh test cargo test --workspace --no-fail-fast
#
# The log goes to the folder that holds the repository (override with REGOLITH_LOG_DIR) as
# NAME-YYYY-MM-DD_HHMMSS.txt, and NAME-latest.txt points at the newest one. Colour codes are
# stripped, a header records the command and the version, and the exit status is the last line.
# The command's own exit status is returned, so it can sit in a script or a `&&` chain.
set -uo pipefail

if [ $# -lt 2 ]; then
    echo "usage: scripts/rlog.sh NAME COMMAND..." >&2
    exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dir="${REGOLITH_LOG_DIR:-$(dirname "$root")}"
mkdir -p "$dir"
name="$1"
shift
file="$dir/${name}-$(date +%Y-%m-%d_%H%M%S).txt"

{
    echo "# $(date -Is)"
    echo "# directory: $PWD"
    echo "# command: $*"
    echo "# $(grep -m1 '^version' "$root/Cargo.toml" | sed 's/^/regolith /')"
    echo
} > "$file"

"$@" 2>&1 | sed -u 's/\x1b\[[0-9;?]*[A-Za-z]//g' | tee -a "$file"
status=${PIPESTATUS[0]}

echo "# exit status: $status" | tee -a "$file"
ln -sf "$file" "$dir/${name}-latest.txt"
echo "log written: $file" >&2
exit "$status"
