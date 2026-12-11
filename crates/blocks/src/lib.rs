//! `regolith-markdown-blocks`: rich blocks and query blocks (section 6.18 of
//! `ARCHITECTURE_AND_DESIGN.md`).
//!
//! A fenced block of a registered kind (`rg-chart`, `rg-query`, `rg-svg`, `rg-html`; `mermaid`
//! belongs to the diagram service) is drawn in place of its source. This crate turns the source
//! of a block into what the interface draws: a deterministic chart SVG, sanitized SVG, a sanitized
//! HTML tree, or typed query rows. The sources are untrusted. Every parser and sanitizer here is
//! total (never panics), bounded in time and size, and keeps to an allowlist.
//!
//! Layout:
//! - [`chart`]: `rg-chart` (YAML to a validated spec to an SVG).
//! - [`sanitize`]: `rg-html` and `rg-svg` allowlist sanitizers.
//! - [`query`]: the query language, its data sources and evaluator.
//! - [`block`]: one call per block, cache keys, print placement, starters.
//!
//! Nothing here runs code, opens the network, reads a file or writes one (P12). A query reads only
//! the index. The YAML subset, the block registry and block discovery live in `md-syntax`, so the
//! editor and this crate cannot disagree about what is a block.

#![forbid(unsafe_code)]

pub mod block;
pub mod chart;
pub mod common;
pub mod html_layout;
pub mod query;
pub mod sanitize;
pub mod service;
pub mod toc;

pub use block::{
    BlockCache, BlockFailure, BlockKey, BlockOutput, DEFAULT_BLOCK_TIMEOUT, Lookup, PrintPlacement,
    QUERY_DEBOUNCE_MS, QueryOutput, RefreshPlan, RenderContext, STARTERS, as_rendered,
    content_hash, plan_print, render_block, starter, starter_block, width_bucket,
};
pub use common::BlockError;
pub use html_layout::{document_of, layout_html};
pub use service::{
    BlockRenderer, Display, JobId, JobReport, MAX_RENDER_THREADS, RenderService, panic_output,
    refused_output, timeout_output,
};
pub use toc::{TocEntry, toc_depth, toc_height, toc_key};
