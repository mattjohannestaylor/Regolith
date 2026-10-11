# Gate 0 checklist

Source: `ARCHITECTURE_AND_DESIGN.md` section 8.5. Sizes are relative effort for one developer: S under a day, M a few days, L a week or more.

- [x] **G0-1** Repository skeleton (this repository).
- [ ] **G0-2** (S, owner) Install the toolchain on the reference machine, push to the repository host, get CI green: `cargo check`, tests, `scripts/check_arch.py`, license check.
- [ ] **G0-3** (S, owner) Record the reference machine in `docs/evidence/reference-machine.md`: exact CPU, storage, kernel, GPU driver versions.
- [ ] **G0-4** (M) Fixture generator and `testkit` for F1 to F7 (section 5.12), seeded and reproducible.
- [ ] **G0-5** (L) Interface contracts, in dependency order: `text-buffer`, `md-syntax` (with the marker contract), `editor-core`, `vault-core`, then `index`, `vcs`, `workspace`, the rest.
- [ ] **G0-6** (L) Traceability table (each REQ ID to a named test) and the tests written as failing. A script fails the build if a REQ ID has no test.
- [ ] **G0-7** (S) Confirm or change the `[A]` budgets in section 7.5 and the `[A]` assumptions across the document.
- [ ] **G0-8** (S, owner) Give D17 a default; skim the defaulted decisions.
- [ ] **G0-9** (M, owner's files) Corpus checks for D7 (PDF renderer) and D8 (OCR) on real sample files.
- [ ] **G0-10** (S) Gate 0 exit review and owner sign-off, recorded in `DECISIONS.md`.
