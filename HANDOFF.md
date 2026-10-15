# HANDOFF: how to continue this work

Written at the end of a session that hit its limit. This is a **work-in-progress** copy of the
repository (version 0.1.1, Gate 0, nothing compiled). Read this file, then `AGENTS.md`, then continue
at section 4.

## 1. Rules that matter most

- **Do not run `cargo`, `rustc`, `rustfmt`, `clippy` or `cargo-deny`** without the owner's explicit approval
  in that conversation (AGENTS.md; it wastes tokens, the owner runs them). `scripts/check_arch.py` calls
  cargo, so it counts. Python tools that do not call cargo are fine, and so is `git`.
  `python3 scripts/check_traceability.py` is the check you can and should run.
- Never claim code compiles, passes or is clippy-clean. Everything here is `[U]` (unverified).
- Never weaken, ignore or delete a failing test to make a check pass. If a test looks wrong, ask the owner
  (or, if it is your own recent test and plainly wrong, fix it and say so).
- If reality contradicts the specification, stop and record a decision in section 10 of
  `ARCHITECTURE_AND_DESIGN.md` **and** `DECISIONS.md` before continuing. Keep section numbers and IDs
  stable; grep before adding an ID (the last decision is D47; D46 is the owner's).
- Edit the specification with a script: backup first, match on the **start of a line**, assert each match
  is unique, diff against the backup. (A pattern that matched two rows cost a failed run this session: `E14`
  appears in two tables.) Keep the copy in the repository identical to the presented copy.
- The owner wants plain language, short replies, honest statements of what was run and what was only read,
  no padding. They defer technical order to you: decide technical matters and say what and why; ask only about
  taste or scope, one or two questions at a time, with plain choices. Avoid jargon ("bake-off" got an angry reply).
- Do not start Gate 1 work (`B1` onward in section 8.5).

## 2. State at a glance

| Task (section 8.5) | State |
|---|---|
| G0-4 fixtures and testkit | Written, **never compiled**. F1 to F7, vault generator, golden-image harness, fault injection, tempdir, digests, `regolith-fixtures` CLI. F5 makes PNG and SVG only (D45). |
| G0-5 interface contracts | **8 of 18 boundaries** have `src/contract.rs` plus acceptance tests: `text-buffer`, `md-syntax`, `md-transforms`, `editor-core`, `vault-core`, `index`, `tasks`, `vcs`. Prose docs exist for the first five only. |
| G0-6 traceability | Done and run. 157 REQ IDs: 78 have real tests, 79 have stubs that fail on purpose. 311 acceptance tests, all expected to fail until Gate 1. |

Counts come from `python3 scripts/check_traceability.py`. Re-run it after any test change, and
`python3 scripts/check_traceability.py --write` to regenerate `docs/contributor/traceability.md`.

## 3. Map of what was added (beyond the 0.1.0 skeleton)

- `crates/testkit/src/`: `rng` (SplitMix64, pinned vectors), `hash`, `text`, `notes` (F1 to F3, line-share
  scheduler), `scripts` (F4), `images` (F5, PNG encoder, late-size provider), `roundtrip` (F6 index, model
  oracle, seeded edits), `a11y` (F7), `golden` (compressed PNG, delta E, update workflow), `faults`
  (`StdFs`, `FaultInjectingFs`, `SharedFaultFs`), `vaultgen` (1k/10k/50k vaults, minimal PDFs), `tempdir`,
  `acceptance` (the `pending` helper), `digest`, and `bin/regolith-fixtures.rs`.
- `fixtures/f6-roundtrip/`: 31 hand-written files, committed, marked `-text` in `.gitattributes`. **Do not put
  a README inside it** (the loader reads every `.md` there). Docs are in `fixtures/README.md`.
- `crates/<crate>/src/contract.rs`: traits, data types and `todo!()` entry points. `lib.rs` re-exports it.
- `crates/<crate>/tests/acceptance.rs` (real tests, written first against the contract) and
  `tests/acceptance_pending.rs` (generated stubs).
- `scripts/check_traceability.py` (verified, with eight kinds of deliberate damage) and
  `scripts/gen_pending_stubs.py` (regenerates stubs; deletes empty stub files).
- `docs/contributor/interfaces/`: README plus prose for the first five contracts. `docs/contributor/traceability.md`
  is generated.
- Decisions this session: D44 (fixture conventions), D45 (F5 formats), D46 (macOS dropped, **owner**), D47
  (`index` depends on `md-syntax`; `resolve_link_among` is one pure function in `vault-core`).

## 4. What to do next, in order

### A. Prose for the three newest contracts (small)
Write `docs/contributor/interfaces/index.md`, `tasks.md` and `vcs.md` in the style of `vault-core.md`: purpose,
the requirement IDs, decisions made where the spec was silent (tag them `[A]`), what the tests exercise, what is
not covered. Update the table in `interfaces/README.md` (it still says three of these are not started).
Assumptions to record, found in the tests: index (unknown `key:value` is a plain term; hierarchical tag
filter; only the last term matches by prefix; no stemming; `quick_switch("")` lists recent then all; the
links field is searchable, so a note linking to `[[Quantum]]` can match "quantum"), tasks (see the `[A]` comments
in `crates/tasks/tests/acceptance.rs`: new occurrence goes below, no date means no recurrence, impossible
dates are not metadata, `[repeat::]` aliases recurrence, ordered lists count as tasks), vcs (unchanged content
creates no snapshot commit, `Regolith-Snapshot:` trailer on checkpoints, 10 MB large-file threshold, `BeforeBulk("sync")`
trigger, UTC buckets for thinning, thinning may rewrite snapshot commit ids so tests identify snapshots by time
and content).

### B. The ten remaining contracts (the main job)
In dependency order, one at a time: **`workspace`, `extract`, `graph`, `media`, `render-diagrams`, `pdf-core`,
`app-model`, `editor-ui`, `app-ui`, `cli`**. (`app` is a composition root: no contract. `cli` is a binary-only crate;
give it a `src/lib.rs` so tests can import it, then a thin `main.rs`.) For each:

1. Read the requirement text. It is already in the stubs: `crates/<crate>/tests/acceptance_pending.rs`
   (requirement plus the section's acceptance paragraph). Read the section in the spec too.
2. Respect `docs/contributor/crate-graph.toml` and spec 4.2. `graph`, `media`, `render-diagrams`, `pdf-core` and
   `app-model` have **no** workspace dependencies, so their contracts use plain types. If you need an edge that
   is not allowed, record a decision (as D47 did) and update the graph, the manifest, `Cargo.lock` and the 4.2 row.
3. Write `src/contract.rs` (traits, data types, `todo!()` entry points; implement only trivially pure helpers and
   give them unit tests) and `lib.rs`. Every public item needs a doc comment.
4. Write real tests in `tests/acceptance.rs` for whatever the contract makes testable, named
   `req_<area>_<n>_<what>`. Make each test call an entry point **first**, so it fails with `not yet implemented`.
   Put sub-aspects that cannot be tested yet in `EXTRA` in `scripts/gen_pending_stubs.py`.
5. `python3 scripts/gen_pending_stubs.py` then `python3 scripts/check_traceability.py --write`.
6. Update the spec status rows ("Interface contracts for every crate boundary", G0-5 size cell), `docs/contributor/gate0-checklist.md`,
   `interfaces/README.md`, and write the prose doc.

Where each requirement lands (see `AREA`/`OVER` in the generator): `workspace` WIN-1..10, DAILY-3, TPL-1/3,
and the sub-aspects VLT-5 (three-way merge for a dirty buffer) and VLT-7 (snapshot before a bulk rename);
`extract` OCR-1..4; `graph` GRPH-1..4, 7 (layout and filters; deterministic given a seed); `media` DRAW, IMG;
`render-diagrams` DGM; `pdf-core` PDF-1..8; `app-model` CMD-1/5, SET-1..4; `editor-ui` ED-4/7/8/9/10 (UI parts
stay pending where there is no toolkit); `app-ui` the rest (VIS, PERF-1, WIN-11, GRPH-5/6/8, GIT-11, FOLD-2, CMD-2).
For the visual constraints (VIS-*) prefer checks that can be scripted (no raster assets, no Material dependency).

### C. Clean up after the macOS decision (D46)
macOS is dropped. Done: D46, D19 status, R22, DOD-1, E14, the waiting-on-owner row, the CI matrix. **Still to do**:
remaining mentions in the spec (7.7 QA matrix, VoiceOver row, the targets paragraph, the packaging list, any
`macos` in `deny.toml` or docs; `grep -n -i macos`). Edit with anchored, unique-match edits; do not rewrite history in the decision log.

### D. Keep the books
After each unit of work: re-run `check_traceability.py --write`, update the spec rows and counts (they say 78/79/311 now),
`DECISIONS.md`, `docs/contributor/gate0-checklist.md`. The final deliverable is the repository zip (root folder `regolith/`)
plus the updated spec, and a short summary of what was done, verified and left untested.

## 5. For the owner's first build (expect this, and handle it well)

Nothing has been through `cargo`. When the owner pastes errors, fix the code, not the tests. Expect typos and a few
borrow-checker issues, not a redesign. Known to-do items for that first run:

- `cargo fmt --all` will reformat a lot (not run). `cargo clippy` is untested.
- `Cargo.lock` was **edited by hand** (dev-dependency edges, the `index` to `md-syntax` edge, version 0.1.1). Cargo may
  rewrite it; tell the owner to commit the result. `scripts/check_arch.py` is untested on the new edges.
- Run `cargo run -p regolith-markdown-testkit --bin regolith-fixtures -- digests --write` once and commit
  `fixtures/DIGESTS.txt`. Until then exactly one testkit unit test fails on purpose, and its message says so.
- `cargo test --workspace --lib` should pass (unit tests: testkit, rng vectors, golden harness, fault injection,
  vault generator, small helpers in the contracts). `cargo test --workspace --tests --no-fail-fast` should show the 311 acceptance
  tests failing. A test that **passes** at Gate 0 is a bug in the test (or a contract that implements too much).
- Two vault-watcher tests wait up to 5 s each. The `vcs` tests need the `git` binary and create real repositories.
- Contracts compile against Rust 1.85 (declared MSRV): no trait upcasting (that is why `as_source()` exists), edition 2024
  (`gen` is a reserved word; `std::env::set_var` is unsafe).

## 6. Lessons from this session (so you do not repeat them)

- **Review every test you write, line by line, against the contract.** In this session that caught: an assertion that
  contradicted another; a helper that read the index before `git status` refreshed it; a fixture whose descriptions kept
  their tags; a PDF stream assertion that split inside `endstream`; an `Arc` trait impl that violates the orphan rule;
  a placeholder test with fake "illustrative" bytes (removed; never ship a test that asserts nothing).
- **Prototype tricky algorithms in Python and check them against a real tool** before porting to Rust (done for deflate vs
  `zlib`, Lab/delta E vs published values, the minimal PDF vs `qpdf`/`pypdf`/`pdftotext`, recurrence/date tables from an
  independent reference, git scenarios against real git, table helpers). Generate expected-value tables with code, not by hand.
- **Rust pitfalls to avoid when you cannot compile**: two-phase borrows (`self.f(self.rng.g())` is an error: compute into a
  local first); `&dyn A` to `&dyn B` upcasting; orphan rule for foreign traits on `Arc<Local>`; `for i in 0..v.len()` indexing
  loops (clippy); a closure capturing `&mut` while another borrow is live.
- Static checks that work without cargo (rebuild them if needed): every `use` in a test file names an item that exists in the
  contract or testkit; every method called on a trait object exists in the trait; brace balance; table cell counts in the spec;
  `Cargo.lock` equals the manifests (parse with `tomllib`).
- Tests that depend on the environment (a real `git`, a real clock, file watchers) must isolate it: local git identity, no
  global config, explicit commit times, bounded waits.

## 7. Open items for the owner (remind them, do not block)

- **Copyright holder name** for licence headers (currently the placeholder "The Regolith contributors"). A copyleft licence does
  not remove the need for a notice: the GPL expects one per file and in `LICENSE`/`NOTICE`. The name can be the owner's, or a
  collective such as "The Regolith contributors" (contributors keep their own copyright, recorded by git history), or an
  organization. It only has to be settled before the first public release; changing it later is easy while the owner is the sole author.
  This is not legal advice.
- A repository host for CI; exact CPU model and storage; 5 to 10 sample PDFs (scanned, math-heavy, non-English, large) for D7 and D8;
  a sanitized part of their real vault for the Obsidian corpus. (macOS tester: none, dropped, D46.)
- D17 (the fallback if the editor validation fails) is the one OPEN decision.
