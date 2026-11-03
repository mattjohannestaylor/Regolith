//! Helpers for the acceptance tests of Gate 0 (task G0-6).
//!
//! Every requirement has at least one named test. Where the code a test needs does not exist yet,
//! the test calls [`pending`] and fails with the requirement and its acceptance text. Where the
//! interface contract (G0-5) is detailed enough, the test is written against it for real and fails
//! only because the entry point is still `todo!()`. Both kinds are listed in
//! `docs/contributor/traceability.md`, and `scripts/check_traceability.py` verifies the list.

/// Fail a test that cannot be written for real yet.
///
/// `id` is the requirement ID. `check` says what the finished test must establish, taken from the
/// specification. The panic message starts with `ACCEPTANCE PENDING` so a test run can be filtered.
pub fn pending(id: &str, check: &str) -> ! {
    panic!("ACCEPTANCE PENDING [{id}]: {check}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "ACCEPTANCE PENDING [REQ-X-1]: must hold")]
    fn pending_panics_with_the_id_and_the_check() {
        pending("REQ-X-1", "must hold");
    }
}
