#!/usr/bin/env bash
# License policy checks (ARCHITECTURE_AND_DESIGN.md 11.1). Needs: cargo install cargo-deny
# UNTESTED: written without running cargo-deny.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo deny --config deny.toml check
# Permissive crates get the stricter policy. index is exempt (nucleo is MPL-2.0); the GPL crates are exempt by definition.
for d in crates/*/; do
  name=$(basename "$d")
  case "$name" in app|app-ui|editor-ui|index) continue ;; esac
  cargo deny --config deny-strict.toml --manifest-path "$d/Cargo.toml" check licenses
done
echo "license checks ok"
