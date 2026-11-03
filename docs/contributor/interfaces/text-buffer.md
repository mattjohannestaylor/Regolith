# text-buffer contract

Requirements: REQ-BUF-1 to REQ-BUF-7 (section 5.3). Invariants: INV-RT-1, INV-RT-2.
Code: `crates/text-buffer/src/contract.rs`. Tests: `crates/text-buffer/tests/acceptance.rs`.

## What it is

The one place text lives. Everything else reads it through `TextSource`, changes it through a
`Transaction`, and follows it through the `Applied` value an edit returns.

- `TextSource`: read-only, object safe. `chunk_at` gives contiguous pieces (a rope has several);
  line, grapheme and word queries sit on top. Implemented by the buffer, by snapshots, by oracles.
- `TextBuffer`: adds version, transactions, undo and redo, groups, saved state, reload, snapshots.
- `TextSnapshot`: an immutable `Send + Sync` view at one version, for workers.
- `open(bytes)` keeps the byte order mark and every line break exactly as read.

## Decisions

- **The crate stays (D4).** The editor engine may keep its own string, but md-syntax, md-transforms,
  vault-core's rename and the test oracle need an engine-independent buffer. The implementation at
  B1 is a rope. Candidates: `ropey` and `unicode-segmentation`, both permissive; adding them needs
  the licence check of section 11.1 first. `[U]`
- **Offsets are UTF-8 byte offsets; the BOM is not part of the text.** `valid_up_to` counts input
  bytes, BOM included.
- **A line break is `\n` or `\r\n`.** A lone `\r` is text. Libraries that treat other characters as
  breaks must be configured, or bypassed. `[A]`
- **Changes are in old coordinates, sorted, non-overlapping.** Order of application is then
  irrelevant and `Applied::map_offset` is simple. That function is implemented in the contract
  (it is pure) and has unit tests in the file.
- **Versions never repeat.** Undo and redo produce new versions. A version names one exact text for
  the buffer's life, so derived data keyed by it can never be stale. (REQ-BUF-7)
- **Typing coalesces by word `[A]`.** A `Typing` transaction joins the previous undo step when that
  step is all `Typing`, the insertion is contiguous with the last one, and the run so far does not
  already contain whitespace followed by a non-space. So typing `ab cd` undoes as `cd`, then `ab `.
  Commands, pastes, widget edits and merges are always their own step. `begin_group`/`end_group`
  make several transactions one step (replace-all).
- **Reload replaces content whether or not the buffer is dirty.** The caller decides first: clean,
  reload silently; dirty, merge and apply the result as an `ExternalMerge` transaction, which is
  one undoable step. INV-RT-2 ("undo everything returns to the original") is defined against the
  text at the last load or reload. `[A]`
- A file with no line break reports `Lf` as dominant. `[A]`

## How the tests use it

`open` is the only entry point, so every test fails now with `not yet implemented: B1`. The
differential test `req_buf_5_buffer_and_oracle_agree_over_random_edits` drives the buffer and the
testkit's model oracle (F6) with the same seeded script and compares text after every operation.
It replays typing as commands, because the oracle counts one undo step per operation and the
buffer coalesces typing.
