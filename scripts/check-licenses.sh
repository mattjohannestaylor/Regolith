#!/usr/bin/env bash
# Kept so that `cargo xtask logged scripts/check-licenses.sh` keeps working. The check is scripts/check_licenses.py, which
# also runs on Windows (`python scripts/check_licenses.py`), where there is no bash.
set -euo pipefail
exec python3 "$(dirname "$0")/check_licenses.py" "$@"
