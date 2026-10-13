//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_cmd_2_pending() {
    pending(
        "REQ-CMD-2",
        r##"Surfaces: a configurable fixed toolbar, a floating bubble on selection, a `/` slash menu for block insertion, and a command palette showing shortcuts.  ACCEPTANCE: Every command has table-driven tests: (text, selection) in, (text, selection) out. Property tests: toggle twice is the identity; commands change only intended ranges."##,
    );
}

#[test]
fn req_fold_2_pending() {
    pending(
        "REQ-FOLD-2",
        r##"Clicking a folder opens its page without collapsing the folder. The folder page can be hidden from the file list (setting)."##,
    );
}

#[test]
fn req_git_11_pending() {
    pending(
        "REQ-GIT-11",
        r##"Status surfaces: per-file marks in the tree, ahead and behind counts in the status bar, optional change marks in the editor gutter.  ACCEPTANCE: AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget."##,
    );
}

#[test]
fn req_grph_5_pending() {
    pending(
        "REQ-GRPH-5",
        r##"Drawing follows HC-9 and 6.14: filled circles, lines and text, with colors from the theme palette (REQ-VIS-5). No glow, gradient or shadow effects. Only visible nodes and edges are drawn. Labels fade in with zoom.  ACCEPTANCE: Same seed and graph give identical layout. Filters match a naive reference implementation on random graphs. Local graph at depth N matches a breadth-first reference. Incremental update moves unchanged nodes less than a set distance. A settled graph produces no frames and about zero CPU. Benchmarks meet 7.5. Goldens at several UI scales. The list view contains exactly the nodes in the drawn graph."##,
    );
}

#[test]
fn req_grph_6_pending() {
    pending(
        "REQ-GRPH-6",
        r##"Interaction: pan, zoom, drag a node, hover to highlight its neighbors and show the link preview (BV-10), click to open the note, modifier-click to open in a new tab, split or window (6.17). Dragged and pinned positions persist in `state.toml` (untracked), never in notes.  ACCEPTANCE: Same seed and graph give identical layout. Filters match a naive reference implementation on random graphs. Local graph at depth N matches a breadth-first reference. Incremental update moves unchanged nodes less than a set distance. A settled graph produces no frames and about zero CPU. Benchmarks meet 7.5. Goldens at several UI scales. The list view contains exactly the nodes in the drawn graph."##,
    );
}

#[test]
fn req_grph_8_pending() {
    pending(
        "REQ-GRPH-8",
        r##"Accessibility: every graph has an equivalent list view of the same filtered data (nodes with their degree, neighbors on selection). Keyboard navigation moves between connected nodes. The accessibility tree exposes the focused node's name and degree.  ACCEPTANCE: Same seed and graph give identical layout. Filters match a naive reference implementation on random graphs. Local graph at depth N matches a breadth-first reference. Incremental update moves unchanged nodes less than a set distance. A settled graph produces no frames and about zero CPU. Benchmarks meet 7.5. Goldens at several UI scales. The list view contains exactly the nodes in the drawn graph."##,
    );
}

#[test]
fn req_perf_1_pending() {
    pending(
        "REQ-PERF-1",
        r##"On a system with more than one GPU, the application selects the low-power adapter (for example the integrated GPU) by default, so a notes app does not wake a discrete GPU. A setting overrides the choice. If no suitable GPU or Vulkan driver is present, it falls back to software rendering and says so (R5). **Acceptance.** AC-PERF-1: on the reference machine, idle and typing sessions leave the discrete GPU in its low-power state, verified with the vendor's tools. AC-PERF-2: forcing the discrete GPU and forcing software rendering both work."##,
    );
}

#[test]
fn req_vis_1_pending() {
    pending(
        "REQ-VIS-1",
        r##"The look is modern and terminal-inspired: flat surfaces, text-led controls, hairline borders, minimal chrome, high information density, restrained motion.  ACCEPTANCE: AC-VIS-1: a CI check fails if any raster file (`png`, `jpg`, `webp`, `gif`, `bmp`, `ico`, `icns`, `tiff`) exists under `crates/` or `assets/`, other than an allowlist for build-generated OS icons. AC-VIS-2: icon and chrome goldens at 100%, 150%, 200% and 300% UI scale show no resampling artifacts. AC-VIS-3: theme token validation checks contrast ratios and required keys, including the ANSI set. AC-VIS-4: a visual review checklist, signed off by the owner, confirms none of the elements excluded by REQ-VIS-2 appear."##,
    );
}

#[test]
fn req_vis_2_pending() {
    pending(
        "REQ-VIS-2",
        r##"Material Design and its derivatives are excluded. The application MUST NOT use ripple or ink effects, elevation shadows, floating action buttons, large-radius tonal containers, or the Material icon set or component kits.  ACCEPTANCE: AC-VIS-1: a CI check fails if any raster file (`png`, `jpg`, `webp`, `gif`, `bmp`, `ico`, `icns`, `tiff`) exists under `crates/` or `assets/`, other than an allowlist for build-generated OS icons. AC-VIS-2: icon and chrome goldens at 100%, 150%, 200% and 300% UI scale show no resampling artifacts. AC-VIS-3: theme token validation checks contrast ratios and required keys, including the ANSI set. AC-VIS-4: a visual review checklist, signed off by the owner, confirms none of the elements excluded by REQ-VIS-2 appear."##,
    );
}

#[test]
fn req_vis_3_pending() {
    pending(
        "REQ-VIS-3",
        r##"The default UI font is proportional. The terminal character comes from styling (REQ-VIS-1, REQ-VIS-5): palette, hairline rules, flat text-led controls and a quiet status line, not from a monospace character grid. Chrome is not required to align to a cell grid. The UI font stays user-selectable and independent of the prose and code fonts (REQ-SET-3), so a monospace UI remains possible but is not the design target or the acceptance baseline. Code, the source view and any terminal-like panel use the code font.  ACCEPTANCE: AC-VIS-1: a CI check fails if any raster file (`png`, `jpg`, `webp`, `gif`, `bmp`, `ico`, `icns`, `tiff`) exists under `crates/` or `assets/`, other than an allowlist for build-generated OS icons. AC-VIS-2: icon and chrome goldens at 100%, 150%, 200% and 300% UI scale show no resampling artifacts. AC-VIS-3: theme token validation checks contrast ratios and required keys, including the ANSI set. AC-VIS-4: a visual review checklist, signed off by the owner, confirms none of the elements excluded by REQ-VIS-2 appear."##,
    );
}

#[test]
fn req_vis_4_pending() {
    pending(
        "REQ-VIS-4",
        r##"All application-drawn graphics are vector (HC-9). Icons are path data or glyphs from an outline font, drawn at any UI scale without bitmap variants. Prefer text and box-drawing characters over icons where they read clearly.  ACCEPTANCE: AC-VIS-1: a CI check fails if any raster file (`png`, `jpg`, `webp`, `gif`, `bmp`, `ico`, `icns`, `tiff`) exists under `crates/` or `assets/`, other than an allowlist for build-generated OS icons. AC-VIS-2: icon and chrome goldens at 100%, 150%, 200% and 300% UI scale show no resampling artifacts. AC-VIS-3: theme token validation checks contrast ratios and required keys, including the ANSI set. AC-VIS-4: a visual review checklist, signed off by the owner, confirms none of the elements excluded by REQ-VIS-2 appear."##,
    );
}

#[test]
fn req_vis_5_pending() {
    pending(
        "REQ-VIS-5",
        r##"Themes are terminal-style palettes: background, foreground, selection, cursor, accent, and a 16-color ANSI-style set that also feeds code and diagram colors. Dark and light schemes ship, plus a high-contrast scheme. Text and control contrast meets WCAG AA.  ACCEPTANCE: AC-VIS-1: a CI check fails if any raster file (`png`, `jpg`, `webp`, `gif`, `bmp`, `ico`, `icns`, `tiff`) exists under `crates/` or `assets/`, other than an allowlist for build-generated OS icons. AC-VIS-2: icon and chrome goldens at 100%, 150%, 200% and 300% UI scale show no resampling artifacts. AC-VIS-3: theme token validation checks contrast ratios and required keys, including the ANSI set. AC-VIS-4: a visual review checklist, signed off by the owner, confirms none of the elements excluded by REQ-VIS-2 appear."##,
    );
}

#[test]
fn req_vis_6_pending() {
    pending(
        "REQ-VIS-6",
        r##"No blur, backdrop, drop-shadow or gradient effects. Motion is short and optional and honors the reduced-motion setting (REQ-SET-2).  ACCEPTANCE: AC-VIS-1: a CI check fails if any raster file (`png`, `jpg`, `webp`, `gif`, `bmp`, `ico`, `icns`, `tiff`) exists under `crates/` or `assets/`, other than an allowlist for build-generated OS icons. AC-VIS-2: icon and chrome goldens at 100%, 150%, 200% and 300% UI scale show no resampling artifacts. AC-VIS-3: theme token validation checks contrast ratios and required keys, including the ANSI set. AC-VIS-4: a visual review checklist, signed off by the owner, confirms none of the elements excluded by REQ-VIS-2 appear."##,
    );
}

#[test]
fn req_vis_7_pending() {
    pending(
        "REQ-VIS-7",
        r##"Raster content is limited to: (a) images embedded in or attached to the user's vault, and rendered pages of PDFs in the vault (D32); (b) thumbnails and other caches derived from (a) under `.regolith/cache/`; (c) operating-system-mandated application icons (for example `.ico`, `.icns` and launcher PNGs), generated from the vector source at build time and never edited by hand; (d) test and harness output (7.4), which is never shipped. Everything else is vector. D31 (what "vector-only on screen" means) and D32 (PDF pages) settle the boundaries.  ACCEPTANCE: AC-VIS-1: a CI check fails if any raster file (`png`, `jpg`, `webp`, `gif`, `bmp`, `ico`, `icns`, `tiff`) exists under `crates/` or `assets/`, other than an allowlist for build-generated OS icons. AC-VIS-2: icon and chrome goldens at 100%, 150%, 200% and 300% UI scale show no resampling artifacts. AC-VIS-3: theme token validation checks contrast ratios and required keys, including the ANSI set. AC-VIS-4: a visual review checklist, signed off by the owner, confirms none of the elements excluded by REQ-VIS-2 appear."##,
    );
}

#[test]
fn req_win_11_pending() {
    pending(
        "REQ-WIN-11",
        r##"Every window has its own focus, IME context, accessibility tree and scale factor, and can sit on a monitor with a different scale from another window (7.7). All windows are driven by the one UI thread and one event loop `[U]`; verify in the bake-off (E18).  ACCEPTANCE: AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order."##,
    );
}
