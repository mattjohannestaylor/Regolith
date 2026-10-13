//! `regolith-markdown-testkit`: fixtures, generators, golden harness, fault injection (dev-only).
//!
//! Requirements: 7.4 (harness), fixtures F1 to F7 of 5.12. Allowed dependencies are defined in
//! section 4.2 of `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: MIT OR Apache-2.0 (D9).
//!
//! What exists (task G0-4):
//!
//! | Fixture | Module | What it is |
//! |---|---|---|
//! | F1, F2, F3 | [`notes`] | Generated notes of 50 KB, 1 MB and 5 MB |
//! | F4 | [`scripts`] | Mixed-script text and grapheme cases |
//! | F5 | [`images`] | Image manifest, late-size provider, PNG and SVG files |
//! | F6 | [`roundtrip`] | Round-trip corpus index, model oracle, seeded random edits |
//! | F7 | [`a11y`] | Accessibility walkthrough |
//!
//! Also here: [`tempdir`] (a temporary directory and a tree digest for disk tests) and
//! [`acceptance`] (the `pending` helper for acceptance tests that cannot be written for real yet).
//!
//! Everything is a pure function of a seed. Generated output is never committed. The generators use
//! no external crate, including for random numbers, so a dependency update cannot change a fixture
//! ([`digest`] records and checks this).
//!
//! Not yet here: the golden-image harness (7.4) and fault injection (7.1). They belong to Gate 1.

#![forbid(unsafe_code)]

pub mod a11y;
pub mod acceptance;
pub mod digest;
pub mod hash;
pub mod images;
pub mod notes;
pub mod rng;
pub mod roundtrip;
pub mod scripts;
pub mod tempdir;
pub mod text;

pub use rng::{DEFAULT_SEED, Rng};
