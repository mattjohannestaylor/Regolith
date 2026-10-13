//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_cmd_1_pending() {
    pending(
        "REQ-CMD-1",
        r##"Every action is a registered command with ID, label, default keybinding and an enabled-when predicate. Toolbar, menus, palette, hotkeys and slash menu dispatch commands.  ACCEPTANCE: Every command has table-driven tests: (text, selection) in, (text, selection) out. Property tests: toggle twice is the identity; commands change only intended ranges."##,
    );
}

#[test]
fn req_cmd_5_pending() {
    pending(
        "REQ-CMD-5",
        r##"Hotkeys are customizable with conflict detection, platform-appropriate defaults, and a printable cheat sheet.  ACCEPTANCE: Every command has table-driven tests: (text, selection) in, (text, selection) out. Property tests: toggle twice is the identity; commands change only intended ranges."##,
    );
}

#[test]
fn req_set_1_pending() {
    pending(
        "REQ-SET-1",
        r##"Settings are TOML. Precedence: defaults, then user-global, then vault. Unknown keys are preserved.  ACCEPTANCE: Theme token validation; a pseudo-locale test catches hard-coded strings; an RTL snapshot test."##,
    );
}

#[test]
fn req_set_2_pending() {
    pending(
        "REQ-SET-2",
        r##"Themes are token files: colors, typography scale, spacing, code theme. Light, dark and auto. A high-contrast theme ships. Reduced-motion and UI-scale settings exist. The visual language is defined in 6.14.  ACCEPTANCE: Theme token validation; a pseudo-locale test catches hard-coded strings; an RTL snapshot test."##,
    );
}

#[test]
fn req_set_3_pending() {
    pending(
        "REQ-SET-3",
        r##"Prose, code and UI fonts are independent. Readable line length is configurable.  ACCEPTANCE: Theme token validation; a pseudo-locale test catches hard-coded strings; an RTL snapshot test."##,
    );
}

#[test]
fn req_set_4_pending() {
    pending(
        "REQ-SET-4",
        r##"All user-visible strings come from message catalogs. English ships; others are contributed. The UI mirrors for right-to-left locales. Dates and numbers follow the locale.  ACCEPTANCE: Theme token validation; a pseudo-locale test catches hard-coded strings; an RTL snapshot test."##,
    );
}
