# Gate 0 checklist

Source: `ARCHITECTURE_AND_DESIGN.md` section 8.5. Sizes are relative effort for one developer: S under a day, M a few days, L a week or more.

- [x] **G0-1** Repository skeleton (this repository).
- [ ] **G0-2** (S, owner) Install the toolchain on the reference machine, push to the repository host, get CI green: `cargo check`, tests, `scripts/check_arch.py`, license check.
- [ ] **G0-3** (S, owner) Record the reference machine in `docs/evidence/reference-machine.md`: exact CPU, storage, kernel, GPU driver versions.
- [~] **G0-4** (M) Fixture generator and `testkit` for F1 to F7 (section 5.12), seeded and reproducible. **Written in 0.1.1, never compiled or run.** F5 generates PNG and SVG only (D45). Owner: first build, then `regolith-fixtures digests --write` once and commit `fixtures/DIGESTS.txt` (until then one testkit test fails on purpose). Not here: golden-image harness and fault injection (Gate 1).
- [~] **G0-5** (L) Interface contracts, in dependency order: `text-buffer`, `md-syntax` (with the marker contract), `editor-core`, `vault-core`, then `index`, `vcs`, `workspace`, the rest. **8 of 18 done** (`text-buffer`, `md-syntax`, `md-transforms`, `editor-core`, `vault-core`, `index`, `tasks`, `vcs`), uncompiled; prose written for the first five only. Not started: `workspace`, `extract`, `graph`, `media`, `render-diagrams`, `pdf-core`, `app-model`, `editor-ui`, `app-ui`, `cli`. See `HANDOFF.md`. See `docs/contributor/interfaces/`.
- [x] **G0-6** (L) Traceability table (each REQ ID to a named test) and the tests written as failing. A script fails the build if a REQ ID has no test. **Done for all 157 REQ IDs**: `scripts/check_traceability.py` was run and rejects eight kinds of damage; the table is `docs/contributor/traceability.md`. 46 requirements have tests written against the G0-5 contracts, 111 have stubs that fail on purpose (they become real tests as contracts are written). The tests themselves have never been compiled or run.
- [ ] **G0-7** (S) Confirm or change the `[A]` budgets in section 7.5 and the `[A]` assumptions across the document.
- [ ] **G0-8** (S, owner) Give D17 a default; skim the defaulted decisions.
- [ ] **G0-9** (M, owner's files) Corpus checks for D7 (PDF renderer) and D8 (OCR) on real sample files.
- [ ] **G0-10** (S) Gate 0 exit review and owner sign-off, recorded in `DECISIONS.md`.
