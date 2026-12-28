# Regolith

## DONT FUCKING TOUCH THIS DOCUMENT WITHOUT MY EXPLICITE APPROVAL

A native, local-first markdown vault in Rust, inspired by Obsidian. Plain `.md` files in a folder, live-preview editing, links, tasks, search, git-backed history, PDFs and images. No web view. Terminal-inspired look, vector-only interface.

## Layout

```
docs/contributor/            the specification: one contract per crate in interfaces/, and invariants-and-acceptance.md
CHANGELOG.md                 release notes with decisions attached to each change
PROGRESS.md                  open work only; finished work and measurements are in CHANGELOG.md
AGENTS.md                    context file for people and coding tools
crates/                      26 crates (short directory names; packages are regolith-markdown-<name>)
third_party/                 pinned upstream dependencies with Regolith patches and provenance
fixtures/                    test inputs; f6-roundtrip/ is the committed corpus
docs/                        bakeoff/ evidence/ user/ contributor/
scripts/                     check_arch.py, check-licenses.sh, x11_capture.py, gen_icons.py, gen_notices.py
assets/icon/                 regolith.svg, the logo: a boot print in lunar soil
packaging/linux/             desktop entry, the tarball recipe, extra deb/rpm/Nix files and their checker
.github/workflows/ci.yml     CI: formatting, clippy, tests, arch/licence and packaging checks
```

## Build

Needs Rust 1.94 or newer (`rust-version` in `Cargo.toml`; developed with 1.100).

```
cargo build --release --bin regolith
cargo check --workspace --all-features
cargo test --workspace --lib
python3 scripts/check_arch.py
scripts/check-licenses.sh
python3 packaging/linux/check_packages.py
```

The full logged check block (keeps its output in `Logs/`) is in `AGENTS.md`. `cargo xtask logged` records each command with the toolchain, tree and exit code. `scripts/test_summary.py` separates the deliberately failing acceptance stubs from real failures and build errors.

## Release gate

One command, from the repository root, runs the whole matrix — the headless checks, a window build and the real-window XTEST and Wayland suites — and keeps its logs in `Logs/<run>/`:

```
cargo xtask logged cargo xtask verify
```
`verify` writes `verification.md` and `verification.json` and exits 0 only when there are no real failures and no blocked layer. `cargo xtask verify --list` prints the steps this checkout would run; `--headless` skips the window and reports the run INCOMPLETE, so it is not a validated app; `--release` additionally demands a clean tree and no remaining stubs, builds the release binary, and runs `scripts/release_smoke.py` (the portable-layout binary from a long host path and an empty working folder: `--test-vault`, File -> Open/Close test vault, log location, temporary copy deletion, and no writes outside `Data/`).

The PDF backend is found without a flag: `REGOLITH_PDFIUM`, then `libpdfium.so` in the repository root, `target/debug/` or `../tmp/lib/`. Somewhere else, add `--pdfium /path/to/libpdfium.so`; without it that layer is reported blocked and the run fails, it is not skipped. The window layers need sway, `xdotool`, `grim`, `wtype` and ImageMagick — the commands that install them are in `AGENTS.md`.

## Running the window

The window needs a vault directory and PDFium for PDF pages:

```
export REGOLITH_PDFIUM=/path/to/libpdfium.so
cargo run --bin regolith -- /path/to/your/vault
# Or run the built binary:
target/release/regolith /path/to/your/vault
```
See `docs/user/` for the editor, blocks, panels and keyboard shortcuts.

### Portable install directory

The release tarball unpacks to one folder with exactly three top-level items: `LICENSE.md`, `Regolith` and `Data/`. Inside `Data/` are `Logs/`, `Models/`, `Cache/`, `State/`, `settings.toml`, `libpdfium.so` and `share/icons/`. Everything the application writes stays inside that folder: logs, settings, the recent-vault list, caches, dictionaries, optional OCR models in `Data/Models`, and the temporary copy of the developer test vault under `Data/Cache/test-vaults`, which is deleted when the test vault is closed. Vaults remain ordinary folders on your system; there are no permanent vault copies inside the install folder.

```
./Regolith [FILE]
```

### Opening a Markdown file with Regolith ("Open With")

The desktop entry lives in the repository as `packaging/linux/regolith.desktop`; the portable tarball ships only its icons under `Data/share/icons` and installs nothing into the system. To register Regolith for Markdown files, copy the entry into your user applications folder and refresh the MIME cache:

```
mkdir -p ~/.local/share/applications
cp packaging/linux/regolith.desktop ~/.local/share/applications/
update-desktop-database ~/.local/share/applications
```

The entry runs `regolith` from `PATH`; put the binary on `PATH` or edit `Exec=` to its absolute path. `update-desktop-database` comes with `desktop-file-utils` on Fedora. Then choose **Open With → Regolith** on a `.md` file, or make it the default. The entry lists `%F`, so selecting several files opens one tab per file, in argument order, with the first focused. A Markdown file with no `.regolith` or `.obsidian` folder above it opens as a loose tab: it is editable, saving writes the file in place, and no `.regolith` folder or recent-vault entry is made for it. With no Regolith instance running, the first launch keeps the older behaviour and opens the file's folder as the vault.

## Seeing the real window in CI/headless environments

`docs/contributor/` describes both harnesses. In short: the Wayland harness (`wayland_capture`) draws in a headless sway session; the XTEST harness (`x11_capture.py`, D138) adds pointer input via Xwayland and is the one that produces the clickable-evidence PNGs under `Logs/`. Neither weakens a test; both are opt-in features so the normal workspace suite stays headless.

## Acceptance tests

Acceptance tests are named `req_<area>_<n>_<what>` in `crates/<crate>/tests/`. A small set of `acceptance_pending.rs` stubs still fail on purpose because their interface (a real OCR engine, cross-platform path tests, measured performance budgets) is not yet present; they are named in `docs/contributor/feature_inventory.md` and in the test files themselves. They are never weakened or ignored to make a run green. When a contract lands, the real test is written in `acceptance.rs` and the stub is deleted.

## Licences

Every crate is AGPL-3.0-or-later (D102, D369). Forked MIT code keeps its notices in `crates/editor-engine/licenses/`. PDFium is BSD-3-Clause/Apache-2.0; its licence text is in `fixtures/pdf-corpus/PDFIUM-LICENSE.txt` and is shipped with the Linux packages.
