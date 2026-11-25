# Regolith

A native, local-first markdown vault in Rust, inspired by Obsidian. Plain `.md` files in a folder,
live-preview editing, links, tasks, search, git-backed history, PDFs and images. No web view.
Terminal-inspired look, vector-only interface.

**Status: 0.4.0 — the GUI runs and is under active review.** A native GPUI window is built and drivable;
its surfaces include a live-preview note editor, the graph, PDF and attachment tabs, version history,
settings, trash, backlinks/tags/tasks, templates, properties and query cards. The window and its
toolbar/menus are checked with an XTEST harness that drives the real app and keeps screenshots and
app logs under `Logs/`. Work is still in progress: the remaining items of the fix ticket
(`/workspace/UNFINISHED_WORK.md`) and six deliberately failing acceptance stubs are tracked in
`progress.md`. **Do not treat the GUI as accepted until the owner has reviewed the evidence and
signed off.** Historical "there is no application yet" wording in older documents is stale.

## Offline operation

Normal local use makes **zero network connections**. Single-instance handoff uses a private local Unix-domain
socket on Linux and Windows, not a TCP/loopback connection, so it does not trigger a network firewall prompt.
Web and email links are shown but never opened in an external application. Vault roots must be local:
UNC shares, mapped network drives and Windows reparse points are refused before scanning or writing.
The only remote-network operations are Git `fetch` and `push` when you explicitly invoke them
(D184, REQ-OFF-1).

## Platforms
Linux is the first target (Wayland and X11), developed and tested on Fedora 44 KDE. Windows 11 is the
second target and is not promised for the first release. **macOS is not supported at all**: it is not
built, tested or packaged, and no issue about it is a commitment. The code stays portable, so a
macOS user can build from source at their own risk (D107, D48, D46).

## Read this first
1. `ARCHITECTURE_AND_DESIGN.md`: the specification.
2. `CHANGELOG.md`: what changed and why, with every decision attached to the change it produced (search for `Decision D`).
3. `progress.md`: the live work log and status board for the fix ticket.
4. `docs/contributor/gate0-checklist.md`: what remains at Gate 0.
5. `docs/user/`: user-facing documentation.

## Layout
```
ARCHITECTURE_AND_DESIGN.md   the specification
CHANGELOG.md                 release notes with decisions attached to each change
progress.md                  live work log for the 31-item fix ticket
AGENTS.md                    context file for people and coding tools
crates/                      26 crates (short directory names; packages are regolith-markdown-<name>)
third_party/                 pinned upstream dependencies with Regolith patches and provenance
fixtures/                    test inputs; f6-roundtrip/ is the committed corpus
docs/                        bakeoff/ evidence/ user/ contributor/
scripts/                     check_arch.py, check-licenses.sh, x11_capture.py, gen_icons.py, gen_notices.py
assets/icon/                 regolith.svg, the logo: a boot print in lunar soil
packaging/linux/             desktop entry, deb/rpm/AppImage/Nix recipes and their checker
.github/workflows/ci.yml     CI: formatting, clippy, tests, arch/licence and packaging checks
```

## Build
Needs Rust 1.94 or newer (`rust-version` in `Cargo.toml`; developed with 1.100).
```
cargo build --release -p regolith-markdown-app
cargo check --workspace --all-features
cargo test --workspace --lib
python3 scripts/check_arch.py
scripts/check-licenses.sh
python3 packaging/linux/check_packages.py
```

The full logged check block (keeps its output in `Logs/`) is in `AGENTS.md`. `cargo xtask logged`
records each command with the toolchain, tree and exit code. `scripts/test_summary.py` separates
the deliberately failing acceptance stubs from real failures and build errors.

## Running the window
The window needs a vault directory and PDFium for PDF pages:
```
export REGOLITH_PDFIUM=/path/to/libpdfium.so
cargo run -p regolith-markdown-app -- /path/to/your/vault
# Or run the built binary:
target/release/regolith /path/to/your/vault
```
See `docs/user/` for the editor, blocks, panels and keyboard shortcuts.

## Seeing the real window in CI/headless environments
`docs/contributor/` describes both harnesses. In short: the Wayland harness (`wayland_capture`)
draws in a headless sway session; the XTEST harness (`x11_capture.py`, D138) adds pointer input via
Xwayland and is the one that produces the clickable-evidence PNGs under `Logs/`. Neither weakens a
test; both are opt-in features so the normal workspace suite stays headless.

## Acceptance tests
Acceptance tests are named `req_<area>_<n>_<what>` in `crates/<crate>/tests/`. A small set of
`acceptance_pending.rs` stubs still fail on purpose because their interface (a real OCR engine,
cross-platform path tests, measured performance budgets) is not yet present; `progress.md` tracks
them. They are never weakened or ignored to make a run green. When a contract lands, the real test
is written in `acceptance.rs` and the stub is deleted.

## Licences
Every crate is GPL-3.0-or-later. Forked MIT code keeps its notices in
`crates/editor-engine/licenses/`. PDFium is BSD-3-Clause/Apache-2.0; its licence text is in
`fixtures/pdf-corpus/PDFIUM-LICENSE.txt` and is shipped with the Linux packages.
