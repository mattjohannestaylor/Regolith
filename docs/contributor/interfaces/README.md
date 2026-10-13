# Interface contracts (task G0-5)

One contract per crate boundary, in dependency order. Each contract is two things that must agree:

- a **compiling sketch**: traits, data types and entry points in `crates/<crate>/src/contract.rs`.
  Entry points (`open`, `parse`, `scan`, `new_editor`, `open_vault`, ...) have `todo!()` bodies;
- **prose and rationale**: the file here.

The acceptance tests (task G0-6) call only the entry points and the trait methods. They fail now
with "not yet implemented" and must pass, unedited, when the implementation arrives. That is how a
contract is kept honest: if a test cannot be written against it, the contract is missing something.

Status: **UNCOMPILED.** None of this has been through `cargo check`, `cargo test` or `clippy`
(AGENTS.md: the agent does not run Rust). The owner's first build will find typos. Expect a short
list of compile errors, not a redesign.

## Evidence tags used in these files

`[V]` run and verified, `[U]` unverified, `[A]` assumption (the specification is silent; this is what
the contract and tests assume, and it can change by editing both and recording it), `[D]` default.

## Boundaries

| Crate | Contract | Prose | Status |
|---|---|---|---|
| `text-buffer` | `src/contract.rs` | [text-buffer.md](text-buffer.md) | sketched, tests written |
| `md-syntax` | `src/contract.rs` | [md-syntax.md](md-syntax.md) | sketched, tests written |
| `md-transforms` | `src/contract.rs` | [md-transforms.md](md-transforms.md) | sketched, tests written |
| `editor-core` | `src/contract.rs` | [editor-core.md](editor-core.md) | sketched, tests written |
| `vault-core` | `src/contract.rs` | [vault-core.md](vault-core.md) | sketched, tests written |
| `index`, `vcs`, `workspace` | not yet | not yet | **not started** |
| `extract`, `tasks`, `graph`, `media`, `render-diagrams`, `pdf-core` | not yet | not yet | **not started** |
| `app-model`, `editor-ui`, `app-ui`, `cli` | not yet | not yet | **not started** |

Requirements that belong to a crate without a contract have **pending** acceptance tests
(`tests/acceptance_pending.rs`): each fails on purpose and carries the requirement text and the
section's acceptance criteria. See [../traceability.md](../traceability.md).

## Changes made to the contracts while writing the tests

Writing the tests exposed gaps. Each was fixed in the contract, not worked around in the test:

- `TextBuffer::as_source` and `TextSnapshot::as_source`: callers hold a `Box<dyn TextBuffer>` and a
  parser wants a `&dyn TextSource`. Trait upcasting needs Rust 1.86; the workspace supports 1.85.
- `Command::ConvertToTable`: REQ-TBL-7 asks for converting a selected TSV or CSV block.
- `Editor::toggle_task` and `EditorError::NotAWidget`: REQ-ED-6 needs a way for a widget to edit.
- `TextBuffer::reload` documented as replacing content whether or not the buffer is dirty.
