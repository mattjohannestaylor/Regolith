//! `regolith-markdown-app`: Binary.
//!
//! Requirements: all. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D9).

fn main() {
    println!(
        "Regolith {} (Gate 0 skeleton: no application yet)",
        env!("CARGO_PKG_VERSION")
    );
}
