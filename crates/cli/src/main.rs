//! `regolith-markdown-cli`: Headless binary.
//!
//! Requirements: headless entry point (INV-ARCH-1). Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: MIT OR Apache-2.0 (D9).

fn main() {
    println!("regolith-cli {} (Gate 0 skeleton)", env!("CARGO_PKG_VERSION"));
}
