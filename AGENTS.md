# Project context

Read ARCHITECTURE_AND_DESIGN.md first. It is the specification.

## Rules
1. Work from requirement IDs. Every change names the IDs it advances.
2. Write acceptance tests first. Never weaken a test to make it pass; ask the owner.
3. Core crates have no GUI or GPU dependency (INV-ARCH-1). Check before adding a dependency. `scripts/check_arch.py` enforces it.
4. Never add a path that parses a note and serializes it back (P2).
5. Never write to a note the user did not edit (INV-NOWRITE).
6. Use the headless harness to look at rendering. Attach evidence to any claim that UI works.
7. A new dependency needs a license check and a reason recorded in DECISIONS.md.
8. If reality contradicts the spec, stop and record a decision before continuing.
9. Stop-the-line conditions are in section 8.3.

## Facts to keep in mind
- Name: Regolith. Crates are `regolith-markdown-<crate>`; directories under `crates/` are short (D29).
- Licenses: `app`, `app-ui`, `editor-ui` are GPL-3.0-or-later; every other crate is MIT OR Apache-2.0. A permissive crate never depends on a GPL crate (D9, 11.1).
- Visual language: terminal-inspired, flat, never Material Design. Vector-only UI; raster only for vault images, PDF pages and caches of them (HC-8, HC-9, 6.14).
- Engine: zorite-editor on GPUI is the provisional choice (D1, D2). Its known gaps are ZG1 to ZG6 in section 5.12.
- Reference machine: Fedora 44 KDE, NVIDIA RTX 3060 Mobile plus Intel iGPU, 32 GB RAM. Windows 11 runs in a GPU-passthrough VM. No macOS hardware (R22).

## Commands
```
cargo check --workspace
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
python3 scripts/check_arch.py        # dependency edges, names, licenses, INV-ARCH-1
scripts/check-licenses.sh            # cargo-deny: needs `cargo install cargo-deny`
```
Golden update, benchmarks and fuzzing: not set up yet (Gate 0, G0-4 and G0-6).

## Current gate
Gate 0 (foundations), in progress. See section 8.5 and docs/contributor/gate0-checklist.md.
