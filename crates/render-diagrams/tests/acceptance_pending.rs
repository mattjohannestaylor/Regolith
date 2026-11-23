//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.

// REQ-DGM-1's remaining clause — Mermaid fences shown as vector cards in the window — is now covered by
// `req_dgm_1_a_mermaid_fence_is_drawn_as_a_vector_card` in `crates/app-ui/tests/acceptance.rs` (gated on the
// `window` feature, which compiles the real backend). The renderer's SVG output and error handling are covered by
// `mermaid_backend.rs`.
