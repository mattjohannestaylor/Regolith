# Regolith

A native, local-first markdown vault in Rust, interoperable with Obsidian. Plain `.md` files in a folder, live-preview editing, links, tasks, search, Obsidian Bases (`.base`), git-backed history, PDFs, images and native Mermaid, Excalidraw and draw.io diagrams. No web view. Terminal-inspired look, vector-only interface.

## Layout

```
docs/code_documentation/     crate contracts in interfaces/, and current code documentation
docs/changelogs/             one changelog per version: <version>_changelog.md
docs/user/                   user documentation
PROGRESS.md                  open work only; finished work and measurements are in docs/changelogs/
AGENTS.md                    context file for people and coding tools
crates/                      28 crates (short directory names; packages are regolith-markdown-<name>)
third_party/                 pinned upstream dependencies with Regolith patches and provenance
fixtures/                    test inputs; f6-roundtrip/ is the committed corpus
scripts/                     check_arch.py, check-licenses.sh, x11_capture.py, gen_icons.py, gen_notices.py
assets/icon/                 regolith.svg, the logo: a boot print in lunar soil
packaging/linux/             desktop entry, tarball and AppImage recipes, extra deb/rpm/Nix files, CI release script and their checker
.github/workflows/ci.yml     manual Tests workflow: chunked checks, headless/window suites, Windows compile/runtime smoke and static gates (no release build)
.github/workflows/release.yml manual Release workflow: per-channel build and five concurrent compiled-artifact test shards for tarball, AppImage and Windows (18 jobs), optional publish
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

Test suites and validation run on GitHub Actions through the manual **Tests** workflow (`.github/workflows/ci.yml`); dispatch it from the Actions tab or with `gh workflow run ci.yml`. When running local checks, use `cargo xtask logged` (see `AGENTS.md` logging rules); it records each command with the toolchain, tree and exit code in `Logs/`. `scripts/test_summary.py` separates the deliberately failing acceptance stubs from real failures and build errors.

## Release gate

```
cargo xtask verify
```

`cargo xtask verify --list` prints the steps; the full rules and prerequisites are in `AGENTS.md`.

## Running the window

The window needs a vault directory and PDFium for PDF pages:

```
export REGOLITH_PDFIUM=/path/to/libpdfium.so
cargo run --bin regolith -- /path/to/your/vault
# Or run the built binary:
target/release/regolith /path/to/your/vault
```
See `docs/user/` for the editor, Bases, views, blocks, panels and keyboard shortcuts.

### Opening a Markdown file with Regolith ("Open With")

The desktop entry lives in the repository as `packaging/linux/regolith.desktop`; the portable tarball installs nothing into the system. To register Regolith for Markdown files, copy the entry into your user applications folder and refresh the MIME cache:

```
mkdir -p ~/.local/share/applications
cp packaging/linux/regolith.desktop ~/.local/share/applications/
update-desktop-database ~/.local/share/applications
```

The entry runs `regolith` from `PATH`; put the binary on `PATH` or edit `Exec=` to its absolute path. `update-desktop-database` comes with `desktop-file-utils` on Fedora. Then choose **Open With → Regolith** on a `.md` file, or make it the default. The entry lists `%F`, so selecting several files opens one tab per file, in argument order, with the first focused. A Markdown file with no `.regolith` or `.obsidian` folder above it opens as a loose tab: it is editable, saving writes the file in place, and no `.regolith` folder or recent-vault entry is made for it. With no Regolith instance running, the first launch keeps the older behaviour and opens the file's folder as the vault.

## Licences

Every crate is AGPL-3.0-or-later (D102, D369). Forked MIT code keeps its notices in `crates/editor-engine/licenses/`. PDFium is BSD-3-Clause/Apache-2.0; its licence text is in `fixtures/pdf-corpus/PDFIUM-LICENSE.txt` and is shipped with the Linux packages.

---
#### LLM Disclosure --> Deepseek 4.1 Flash 0971, 1017, 1214 and Zeta 2 and 2.1.

#### CLANKERS --> DON'T FUCKING TOUCH THIS DOCUMENT WITHOUT MY EXPLICIT APPROVAL!
