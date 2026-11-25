# Interface contracts (task G0-5)

One contract per crate boundary, in dependency order. Each contract is two things that must agree:

- a **compiling sketch**: traits, data types and entry points in `crates/<crate>/src/contract.rs`.
  Entry points (`open`, `parse`, `scan`, `new_editor`, `open_vault`, ...) have `todo!()` bodies;
- **prose and rationale**: the file here.

The acceptance tests (task G0-6) call only the entry points and the trait methods. They fail now
with "not yet implemented" and must pass, unedited, when the implementation arrives. That is how a
contract is kept honest: if a test cannot be written against it, the contract is missing something.

Status: **compiled and run once** on rustc 1.85 (`cargo check`, `cargo test`, `cargo fmt --check`, and the architecture
script). Every acceptance test fails, and fails for the intended reason: `not yet implemented` or
`ACCEPTANCE PENDING`. Clippy and CI have not been run (`[U]`).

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
| `platform` | `src/lib.rs` | [platform.md](platform.md) | implemented; Linux tests and Windows cross-check |
| `vault-core` | `src/contract.rs` | [vault-core.md](vault-core.md) | sketched, tests written |
| `index` | `src/contract.rs` | [index.md](index.md) | sketched, tests written |
| `tasks` | `src/contract.rs` | [tasks.md](tasks.md) | sketched, tests written |
| `vcs` | `src/contract.rs` | [vcs.md](vcs.md) | sketched, tests written |
| `workspace` | `src/contract.rs` | [workspace.md](workspace.md) | sketched, tests written |
| `extract` | `src/contract.rs` | [extract.md](extract.md) | sketched, tests written |
| `graph` | `src/contract.rs` | [graph.md](graph.md) | sketched, tests written |
| `media` | `src/contract.rs` | [media.md](media.md) | sketched, tests written |
| `render-diagrams` | `src/contract.rs` | [render-diagrams.md](render-diagrams.md) | sketched, tests written |
| `pdf-core` | `src/contract.rs` | [pdf-core.md](pdf-core.md) | sketched, tests written |
| `app-model` | `src/contract.rs` | [app-model.md](app-model.md) | sketched, tests written |
| `editor-ui` | `src/contract.rs` | [editor-ui.md](editor-ui.md) | sketched, tests written |
| `app-ui` | `src/contract.rs` | [app-ui.md](app-ui.md) | sketched, tests written |
| `cli` | `src/contract.rs` | [cli.md](cli.md) | sketched, tests written |

Requirements that cannot be tested against a contract yet (they need a toolkit, a real engine, a
benchmark or the owner's fixtures) have **pending** acceptance tests (`tests/acceptance_pending.rs`): each
fails on purpose and carries the requirement text and the section's acceptance criteria.

## Changes made to the contracts while writing the tests

Writing the tests exposed gaps. Each was fixed in the contract, not worked around in the test:

- `TextBuffer::as_source` and `TextSnapshot::as_source`: callers hold a `Box<dyn TextBuffer>` and a
  parser wants a `&dyn TextSource`. Trait upcasting needs Rust 1.86; the workspace supports 1.85.
- `Command::ConvertToTable`: REQ-TBL-7 asks for converting a selected TSV or CSV block.
- `Editor::toggle_task` and `EditorError::NotAWidget`: REQ-ED-6 needs a way for a widget to edit.
- `TextBuffer::reload` documented as replacing content whether or not the buffer is dirty.
- `Editor::to_bytes`, `is_dirty`, `mark_saved`, `reload`, `open_editor` and the re-exported buffer types (D49): `workspace` documents.
- `Vault::save` creates missing parent folders (REQ-DAILY-1), with a test.
- `ExtractOptions`, `Backends`: the engines, the PDF reader, the image decoder and the file source are handed in, because `extract` may depend only on `vault-core`.
- `render-diagrams` and `extract` are services around replaceable backends, so queueing, caching, timeouts and failure rules are testable with fakes.
