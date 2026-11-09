//! `regolith-markdown-graph`: Graph model from a node and edge list, filters, local-graph extraction, force-directed layout (deterministic, cancellable), hit-testing.
//!
//! Requirements: REQ-GRPH (the headless parts). Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/graph.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod large;
mod layout;
mod model;
mod text;

pub use contract::*;
pub use large::{LARGE_GRAPH_NODES, LargeGraphNotice, apply_large_graph_default};
