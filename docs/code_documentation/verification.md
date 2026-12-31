# Verification: one command, one verdict

`cargo xtask verify` is the release gate. It runs every locally possible layer, in one
`Logs/<run>/` folder, and writes `verification.md` and `verification.json` there.

```
cargo xtask verify                 # full: headless + window build + XTEST + Wayland
cargo xtask verify --headless      # headless only; report says INCOMPLETE
cargo xtask verify --no-wayland    # skip the Wayland layer only
cargo xtask verify --pdfium PATH   # choose libpdfium.so
cargo xtask verify --list          # print the steps this checkout would run; run nothing
```

`--list` is the authority for the step list: it builds the same plan with the same flags and
preflights. `AGENTS.md` points at it instead of copying the steps (D207).

Exit code 0 means **every step passed and no layer was blocked**. `--headless` cannot produce a
complete pass; a headless green run says nothing about the window.

A run folder carries a `.active` marker while the command that owns it is still writing. The log
pruner skips marked folders, so running `cargo xtask logged` in another terminal cannot delete the
screenshots and report of a gate that is still running.

## Layers

| Layer | Covers | Command inside the gate |
|---|---|---|
| L1 unit/pure | parsers, models, state machines | `cargo test --workspace` |
| L2 headless acceptance | contracts, files, command wiring | same test run |
| L3 headless rendering | real surfaces drawn without a compositor | `tests/screenshots.rs` |
| L4 real window | mouse and keyboard hit-testing, app-log effects | `tests/x11_capture.rs`, `tests/wayland_capture.rs` |
| L5 external | PDF render corpus and Poppler comparison (real, in the gate), English OCR (real, when the models are installed), SVG/annotation goldens (real), accented OCR, Windows/macOS filesystems and mixed DPI | three pending stubs; reported NOT RUN; Windows-only acceptance tests are not compiled or run by the Linux gate |

The three deliberate stubs in `acceptance_pending.rs` are the only allowed failures:
`REQ-OCR-2`, `REQ-VLT-8` and `REQ-WIN-11`. `scripts/test_summary.py` separates them from real
failures and build errors and prints a `pending requirements:` line; the gate's `pending allowlist`
step fails if any other requirement ID is pending, so adding a new stub cannot make the gate green.

## What a scenario must satisfy

`scripts/check_ui_coverage.py` (and `req_qc_2_every_xtest_scenario_has_an_assertion`) requires:

- the scenario tables in `scripts/x11_capture.py` and `crates/app-ui/tests/x11_capture.rs` match;
- every scenario has at least one action (a wait-only capture scenario is allowed, but it must still
  have an assertion);
- every scenario name is read by a test outside the scenario list (an assertion on its screenshot or
  app-log markers);
- every formatting button in `FORMAT_BUTTONS` has a named click in the `formatting` scenario and its
  `formatting <id>` log line is asserted (`req_qc_1_every_formatting_button_has_a_click`).

A scenario added without a test fails `cargo xtask verify` at the `ui coverage` step. A formatting
button added without a click fails it too. The static step also runs `scripts/inventory_buttons.py`,
which exits non-zero on any unmapped or duplicate formatting control. After the XTEST run the gate's
`ui control runtime` step runs `scripts/inventory_controls.py --logs <run>`, which requires every
mapped control's marker to appear in its scenario's real app log from that run. The `ocr` scenario
is skipped when the optional `ocrs` models are not installed; the runtime check marks its one
control NOT RUN explicitly in that case. The new `context-print` scenario covers the Outline
context menu's Print row through the portal. This is the structural answer to "exercise every
button": no control can silently escape the automated run.

The harness repeats a left click only when the app logged no press at all within 15 seconds; a late click is waited for, so one that opened a menu is never repeated (D234). A one-name `--scenarios` subset in `--all` mode writes to the same
`x11-screenshots-<scenario>` folder as the full suite, so a failed scenario can be re-run alone and
the Rust assertion reads it.

The XTEST suite runs in parallel shards (D221). `x11_capture.py --all --shards N --shard I` starts one
sway/Xwayland session per shard, claims that shard's own display under a short lock (a display that
answered before the shard started, or that another live shard claimed, is not its own), and gives it a
disjoint slice of the scenarios, dealt longest-first by action count so the shards finish together.
`REGOLITH_X11_SHARDS` sets N (default: a third of the CPU count, at most six; 1 restores the serial
run). Every scenario still runs exactly once and every assertion is unchanged. A scenario that stops
making progress fails by name after `--scenario-budget` seconds (default 240), and the Rust harness
prefixes each shard's output with `[shard i/n]` and names the shard that failed.

Every scenario records where its wall time went (D222): `timings.json` beside its `manifest.json` holds
the phases (vault copy, sway start, app start, app ready, actions, shots, teardown), every action's
duration and the capture that followed it, the three slowest actions and the child-process counts. The
same numbers are printed as one `timing <scenario>:` line, so a slow scenario names its cost instead of
being a single number. Batch runs pass `--pace 0.25`, which scales only mechanical waits (pointer
motion, click edges); a scenario's own `wait` durations are not scaled. `gm` (GraphicsMagick) is used
for the manifest's colour count when it is installed, because it returns the same count about ten times
faster than ImageMagick's `identify`; `identify` remains the fallback.

The editor's own layout cost is outside the app's frame `build` metric: `request_layout` shapes the
whole note after `render()` returns. Set `REGOLITH_SHAPE_DEBUG=1` to make it log
`[shape] <lines> lines in <ms> ms` per pass (D222).

## Benchmarking the real window

The unit benchmarks under `crates/*/tests/` time pure code; `scripts/gui_bench.py` (driven by
`crates/app-ui/tests/gui_bench.rs`) times the shipped window. It reuses this XTEST harness to type
into a real note, click Bold and Save, and open a rich-block note, a diagram note, a query note, the
sample PDF and an image, then reads the app's own `perf` records: one `[shape]` per edit, the
keystroke budget of the table, and the ten-second frame summary. The same typing is run in a
one-note and a 2,000-note vault; the second may not cost more than twice the first, which is what a
vault tree rebuilt on every keystroke would break. It is not part of `verify` (two minutes, and the
numbers are machine-dependent):

```
REGOLITH_BENCH=1 cargo test -p regolith-markdown-app-ui --features x11-capture \
    --test gui_bench -- --nocapture
```

The report is `Logs/<run>/gui-bench/bench.md`. A debug build gets the 20x keystroke-budget factor
the other benchmarks use; the PDF row says NOT RUN without `REGOLITH_PDFIUM`.

The `packaging` step runs `packaging/linux/check_packages.py`, which checks every packaging script
against the icon generator and the licence files, and invokes `packaging/windows/check_packages.py`
for the Windows portable release layout, pinned PDFium inputs and `.github/workflows/release.yml`
(including its `platforms` and `publish_release` inputs and its per-channel `tarball_build`/
`tarball_tests`, `appimage_build`/`appimage_tests` and `windows_build`/`windows_tests` jobs). The
checkers require each channel to build and package in its own job and exercise its own artifact in
five separate concurrent test-shard jobs on their own runners (`--shards 5 --shard 0..4`, 18 jobs
for all three channels with the three builds), with the Windows artifact shards running
`scripts/windows_runtime_smoke.py --zip --shards 5 --shard N` and the Tests Windows job running
`scripts/windows_runtime_smoke.py --app`. The Linux checker caught that `build_deb.sh` and `appimage.sh` were committed without
their executable bit even though the script itself claimed they had it; both now carry mode 100755,
and the step is part of the gate so the mode cannot silently regress.

## Release smoke

`cargo xtask verify --release` also builds `target/release/regolith` (`cargo build --release --bin
regolith --locked`) and runs `scripts/release_smoke.py --app target/release/regolith --pdfium PATH`.
The smoke stages the portable install layout (`Regolith`, `README.md`, `LICENSE.md`, `DEPENDENCIES.md`, `Bin/`, `Data/`) in a fresh folder
outside the repository whose path is longer than the 107-byte AF_UNIX socket limit, and runs the
release binary from an empty working folder with isolated `HOME`/`XDG_*`/`TMPDIR` guards: `--version`, `--test-vault` (the embedded fixture's temporary copy
under `Data/Cache/test-vaults`, compared file for file with `test_vaults/test_vault_primary/`, deleted on close, log in
`Data/Logs`), and the real-window File -> Open test vault / Close test vault rows through
`scripts/x11_capture.py --scenario menu-rows --app-cwd <empty folder>`. It fails if the binary needs
a fixture folder beside it, cannot start or write its log from the long install path, writes
outside `Data/`, leaves a test-vault copy behind, or exits non-zero on Quit. The long path covers the
0.5.3 launch bug where the host's 111-byte workspace prefix pushed the single-instance socket past
the AF_UNIX limit; the 0.5.2 test vault gap was the earlier release-only failure, when source-tree
tests handed the repository fixture explicitly and never ran a shipped-layout binary. The pure parts
(layout staging, long staging path, fixture comparison, log parsing, isolated environment) are tested
by `scripts/test_release_smoke.py` in the `python tests` step.

`scripts/ci_watch.py` dispatches a manual workflow or watches a run ID through the GitHub REST API.
It prints and appends timestamped per-job step counts, active steps and completion progress to
`Logs/github-actions-<run-id>.log`, downloads the job logs when the run finishes, and exits non-zero
on failure. `python3 scripts/ci_watch.py dispatch ci.yml` starts a workflow;
`python3 scripts/ci_watch.py watch <run-id>` follows one. It reads the token from
`GITHUB_TOKEN`/`GH_TOKEN` or `.git/regolith_actions_token` and never prints it.

The GitHub Actions **Release** workflow runs the compiled release artifacts themselves. Each Linux
channel has its own build job and five concurrent artifact-test shard jobs on separate runners:
`tarball_build` and `appimage_build` run `packaging/linux/ci_release.sh` with one `FORMAT` each in
the pinned Ubuntu 22.04 container, and the five `tarball_tests` / `appimage_tests` matrix shards
run `scripts/artifact_suite.py --kind tarball|appimage --shards 5 --shard N` on separate
`ubuntu-24.04` runners. Every shard verifies the artifact checksum and layout and runs its disjoint
fifth of the `x11_capture` suite plus `scripts/inventory_controls.py --scenarios <slice>` with
`REGOLITH_APP_BIN` pointing at the shipped executable through an isolation wrapper; shard 0 also runs
`scripts/release_smoke.py --install` (tarball) or `scripts/appimage_smoke.py --package` (AppImage)
on the extracted package, and every shard installs the optional OCR models into the artifact's
`Data/Models`. The `windows_build` job and five `windows_tests` matrix shards are separate
`windows-latest` jobs; each shard verifies the portable zip and runs
`scripts/windows_runtime_smoke.py --zip --shards 5 --shard N`, covering the start contract, real
window capture, keyboard-created and saved note, vault close/delete, clean quit, fresh `Data/` and
no writes outside `Data/` across the five runners. Three channels are 3 builds + 15 test shards =
18 concurrent jobs, under the Free-plan 20-job limit. The manual **Tests** workflow has a `windows`
job that compiles the workspace, runs targeted Windows tests and runs the full
`scripts/windows_runtime_smoke.py --app target/debug/regolith.exe` unchanged.

## Hard prerequisites

The full gate needs:

- `sway`, `swaymsg` (or `SWAY_BIN` / `SWAYMSG_BIN`), `grim`, `xdotool` (or `XDOTOOL_BIN`)
- `gm` from GraphicsMagick for fast colour counts, or ImageMagick's `identify` as the fallback
- `wtype` for the Wayland layer
- `Xvfb` for the release smoke (`--release` only; `XVFB_BIN` overrides)
- `xdg-desktop-portal` and `xdg-desktop-portal-gtk` for the portal scenarios (`print`, `theme-portal`,
  `vault-portal`): the harness starts a private D-Bus session, starts the GTK backend first and waits
  for its bus name, then starts the front-end and waits for `org.freedesktop.portal.Desktop`. A
  missing portal fails those scenarios rather than reporting BLOCKED, so it belongs in the
  prerequisites.
- `libpdfium.so`: `--pdfium`, `REGOLITH_PDFIUM`, the repository root, `target/debug/`, or
  `../tmp/lib/` (the container scratch convention)

Missing tools are a BLOCKED layer with a message, not a skipped pass. PDFium is a native shared
library loaded at run time; the `pdfium-render` crate is only the binding and does not ship it. The
loader is `crates/pdf-core/src/pdfium_backend.rs`.

## Known limits (not claims)

- Most XTEST clicks use coordinates measured from a real 1920x1080 capture. They are automated and
  asserted, but a layout change requires re-measuring. The formatting bar's controls are the
  exception: its two rows and mode-specific row 2 are model-driven from the toolbar tables in
  `crates/app-ui/src/contract.rs`.
- The window screenshot assertions check that a capture exists and is not nearly blank, not that it
  looks right. Golden images cover the SVG scene (`req_draw_1`) and the image editor's annotations and
  free rotation (`req_img_4`); they are generated by the tests and committed, and `CI=1` makes a
  missing golden a failure rather than writing one (D205). `scripts/compare_references.py` compares chosen window captures with the committed references in `fixtures/visual-reference/x11/` in every full gate (D262).
- Three external-resource clauses stay NOT RUN in this container: `req_ocr_2` (accented languages),
  `req_vlt_8` (Windows/macOS path behaviour), `req_win_11`. `req_pdf_1` was retired once generated
  math, CJK and 400-page fixtures joined the gate (D215). The PDFium corpus sweep and the Poppler
  comparison and the SVG and annotation goldens run for real.
- The `ocr` XTEST scenario runs only when the two `ocrs` models are installed
  (`python3 scripts/fetch_ocr_models.py`); without them it is skipped and the runtime control check
  records its one control as NOT RUN rather than passing it.
- Missing `blocks` golden files now fail instead of being written silently; regenerate them with
  `REGOLITH_UPDATE_GOLDEN=1` under `cargo xtask logged` when a deliberate output change lands.
- The gate runs on this container's Linux/X11 path. Windows-only acceptance tests
  (`crates/platform/tests/acceptance.rs` and the Windows cases in `workspace`, `vault-core` and
  `app-ui`) are compiled out on Linux; the manual Tests workflow's `windows` job compiles the
  workspace with all targets and features and runs the targeted Windows tests, and the manual Release
  workflow runs the packaged `Regolith.exe` through `scripts/windows_runtime_smoke.py --zip` on its
  five Windows artifact-test shard runners. Print, PDF rendering, IME, mixed-DPI and Windows 11 desktop
  checks remain owner work.

## Roadmap for the GUI suite

1. **Runtime control manifest.** Register `(id, rectangle, enabled)` per visible control in a
   test-only map, exposed over the existing private socket. The XTEST harness then reads rectangles
   and clicks centres by id instead of using measured constants. This removes the largest maintenance
   cost and makes runtime enumeration exact. D358 added the runtime half — every mapped control
   must appear in the real app log of its scenario — but click coordinates are still measured.
2. **One command registry.** Own id, label, icon, key binding, enabled predicate and handler once;
   render menus, palette, toolbar and context rows from it. Today the same command exists in several
   tables.
3. **Split `crates/app-ui/src/window.rs`** (13,000+ lines) into menu, toolbar, panels, PDF, graph,
   tabs and dispatch modules after the registry lands.
4. Done: a fixed test clock (`REGOLITH_FAKE_UNIX`, set by the harness; captures show 2026-12-04).
5. Done: golden comparison of window captures with a tolerance and an update mode (D262).
6. Done: `cargo xtask verify --release` treats the pending stubs as a failure.