//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_cmd_6_pending() {
    pending(
        "REQ-CMD-6",
        r##"A Print command prints the open note through the system print dialog, so the system's own "Print to PDF" covers PDF output (D50). `[A]` A note prints as in Reading mode (rendered headings, lists, tables, images and diagrams) in light print colors whatever the current theme, with page breaks that never split a line of text and no application chrome. Printing never changes the note. The command has a default keybinding that does not clash with the command palette.  ACCEPTANCE: Every command has table-driven tests: (text, selection) in, (text, selection) out. Property tests: toggle twice is the identity; commands change only intended ranges."##,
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
fn req_vis_1_pending() {
    pending(
        "REQ-VIS-1",
        r##"The look is modern and terminal-inspired: flat surfaces, text-led controls, hairline borders, minimal chrome, high information density, restrained motion.  ACCEPTANCE: AC-VIS-1: a CI check fails if any raster file (`png`, `jpg`, `webp`, `gif`, `bmp`, `ico`, `icns`, `tiff`) exists under `crates/` or `assets/`, other than an allowlist for build-generated OS icons. AC-VIS-2: icon and chrome goldens at 100%, 150%, 200% and 300% UI scale show no resampling artifacts. AC-VIS-3: theme token validation checks contrast ratios and required keys, including the ANSI set. AC-VIS-4: a visual review checklist, signed off by the owner, confirms none of the elements excluded by REQ-VIS-2 appear."##,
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
