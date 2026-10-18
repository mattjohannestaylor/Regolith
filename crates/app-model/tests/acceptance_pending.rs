//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_set_3_pending() {
    pending(
        "REQ-SET-3",
        r##"Prose, code and UI fonts are independent. Readable line length is configurable.  ACCEPTANCE: Theme token validation; a pseudo-locale test catches hard-coded strings; an RTL snapshot test."##,
    );
}

#[test]
fn req_set_4_dates_and_numbers_follow_the_locale() {
    pending(
        "REQ-SET-4",
        r##"Dates and numbers are formatted by locale (CLDR data), plural rules are applied, and a pseudo-locale scan of the interface sources finds no hard-coded string. The RTL snapshot test lives in app-ui. Needs the formatting library and the toolkit."##,
    );
}
