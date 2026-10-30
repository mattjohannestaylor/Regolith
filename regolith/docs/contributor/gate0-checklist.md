# Gate 0 checklist

Source: `ARCHITECTURE_AND_DESIGN.md` section 8.5. Sizes are relative effort for one developer: S under a day, M a few days, L a week or more.

- [x] **G0-1** Repository skeleton (this repository).
- [ ] **G0-2** (S, owner) Install the toolchain on the reference machine, push to the repository host, get CI green: `cargo check`, tests, `scripts/check_arch.py`, license check.
- [ ] **G0-3** (S, owner) Record the reference machine in `docs/evidence/reference-machine.md`: exact CPU, storage, kernel, GPU driver versions.
- [~] **G0-4** (M) Fixture generator and `testkit` for F1 to F7 (section 5.12), seeded and reproducible. **Written in 0.1.1; compiled and its tests run in 0.1.2 (one compile error fixed, digests recorded).** F5 generates PNG and SVG only (D45). Owner: first build, then `regolith-fixtures digests --write` once and commit `fixtures/DIGESTS.txt` (until then one testkit test fails on purpose). Not here: golden-image harness and fault injection (Gate 1).
- [x] **G0-5** (L) Interface contracts, in dependency order: `text-buffer`, `md-syntax` (with the marker contract), `editor-core`, `vault-core`, then `index`, `vcs`, `workspace`, the rest. **18 of 18 done** and compiling on rustc 1.85 `[V]`. Prose is in `docs/contributor/interfaces/` (see its README for the list). Decisions made on the way: D49. See `HANDOFF.md`.
- [x] **G0-6** (L) Traceability table (each REQ ID to a named test) and the tests written as failing. A script fails the build if a REQ ID has no test. **Done for all 158 REQ IDs**: `scripts/check_traceability.py` rejects eight kinds of damage; the table is `docs/contributor/traceability.md`. 134 requirements have tests written against the contracts, 24 have stubs that wait for a toolkit, an engine or a benchmark. 439 of the 440 tests were run once and fail as intended.
- [ ] **G0-7** (S) Confirm or change the `[A]` budgets in section 7.5 and the `[A]` assumptions across the document.
- [ ] **G0-8** (S, owner) Give D17 a default; skim the defaulted decisions.
- [ ] **G0-9** (M, owner's files) Corpus checks for D7 (PDF renderer) and D8 (OCR) on real sample files.
- [ ] **G0-10** (S) Gate 0 exit review and owner sign-off, recorded in `DECISIONS.md`.
