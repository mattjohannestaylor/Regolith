#!/usr/bin/env bash
# License and advisory checks (ARCHITECTURE_AND_DESIGN.md 11.1, D102). Needs: cargo install cargo-deny
# UNTESTED: written without running cargo-deny.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo deny --config deny.toml check
echo "license checks ok"
