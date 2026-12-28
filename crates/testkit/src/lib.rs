//! `regolith-markdown-testkit`: fixtures, generators, golden harness, fault injection (dev-only).
//!
//! Requirements: 7.4 (harness), fixtures F1 to F7 of 5.12. Allowed dependencies are defined in
//! section 4.2 of `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: AGPL-3.0-or-later (D102, D369).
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
//! Also here:
//!
//! - [`vaultgen`]: synthetic vaults of 1,000, 10,000 and 50,000 notes with links, tags, tasks, images and PDFs (7.3);
//! - [`golden`]: the golden-image harness (7.4): compressed PNG, comparison with a tolerance and a
//!   perceptual metric, and the update workflow. It compares images; the rasterizer that makes them
//!   belongs to `editor-ui`;
//! - [`faults`]: fault injection for the vault's disk operations (7.1, AC-VLT-2);
//! - [`tempdir`]: a temporary directory and a tree digest for disk tests;
//! - [`acceptance`]: the `pending` helper for acceptance tests that cannot be written for real yet.
//!
//! Everything is a pure function of a seed. Generated output is never committed. The generators use
//! no external crate, including for random numbers, so a dependency update cannot change a fixture
//! ([`digest`] records and checks this).
//!
//! Not here: a software rasterizer for the editor (with bundled test fonts, 7.4), fuzzing and soak
//! drivers (7.1, 7.6), and benchmarks (7.5). Those need the code they exercise and arrive with it.

#![forbid(unsafe_code)]

pub mod a11y;
pub mod acceptance;
pub mod digest;
pub mod faults;
pub mod golden;
pub mod hash;
pub mod images;
pub mod notes;
pub mod rng;
pub mod roundtrip;
pub mod scripts;
pub mod tempdir;
pub mod text;
pub mod vaultgen;

pub use rng::{DEFAULT_SEED, Rng};
