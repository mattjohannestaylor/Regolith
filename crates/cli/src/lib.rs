//! `regolith-markdown-cli`: Headless binary.
//!
//! Requirements: headless entry point (INV-ARCH-1). Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102).
//!
//! The crate has a library part so that tests can drive the commands without starting a process;
//! `main.rs` is a thin wrapper around [`run_args`].
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/cli.md`.

#![forbid(unsafe_code)]

mod commands;
pub mod contract;

pub use contract::*;
