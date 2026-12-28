# cli contract

Requirements: none of its own; INV-ARCH-1, P9 (the core is a library), R17 (a compat check). Code:
`crates/cli/src/contract.rs` (the binary `main.rs` is a thin wrapper). Tests:
`crates/cli/tests/acceptance.rs`, named `req_cli_<n>_<what>`.

## What it is

A headless way to use the cores: rebuild the index, search, report broken links, and prove that opening
and saving a note changes no byte. It uses the cores only, never a window, and never writes a note
(INV-NOWRITE); the only thing it writes is derived data under `.regolith/cache/`.

Grammar: `regolith-cli [--json] <command> <vault> [arguments]`. Commands: `reindex`, `search <query>
[--limit N]`, `lint`, `roundtrip-check`, `help`, `--version`. There is no `export` (D50); `export` is a usage error.

## Decisions `[A]`

- **Exit codes**: 0 success; 1 the command ran and found something to report (no search hit, a lint
  problem, a round-trip difference), like grep; 2 usage error (reason and usage text on stderr); 3 it
  could not run (no such vault).
- **Output**: `search` prints one vault path per hit (`--json`: `{"path":"..."}`); `lint` prints
  `path: unresolved link [[target]]` sorted by path; `roundtrip-check` prints `path: round trip differs`
  or `path: not valid UTF-8`, then `checked N notes`; `reindex` prints `indexed N files`.
- **Search limit** defaults to 50.

## What the tests exercise

Parsing every command and every kind of usage error; help and version; exit codes; search, lint and
round-trip output; reindex writing only derived data; and that no command ever writes a note.
