# third_party: vendored code

## zorite-editor 0.11.2 with the fenced-block provider (D68, REQ-BLK-17)

- `zorite-editor-0.11.2-regolith/`: the published crate `zorite-editor` version **0.11.2** (MIT,
  https://crates.io/crates/zorite-editor), with two small patches applied, in this order (block provider, then fold state). Everything else is unchanged.
- `patches/regolith-block-provider.patch`: the patch, as a unified diff (`diff -ruN -x Cargo.toml.orig`).
- `patches/regolith-fold-state.patch`: a second patch, applied after the first, that adds
  `EditorState::folded_headings()` and `set_folded_headings()` so the host can keep heading folds in its state file
  (REQ-ED-13). Checked the same way: pristine + both patches == `zorite-editor-0.11.2-regolith/src`.
  To check it, unpack the pristine crate (`curl -L https://static.crates.io/crates/zorite-editor/zorite-editor-0.11.2.crate`,
  then `tar xzf`), and from the folder that contains `zorite-editor-0.11.2/` run `patch -p1 < patches/regolith-block-provider.patch`.
  The result's `src/` must equal the `src/` folder here. This was checked by copying the pristine tree and applying the patch.

### What the patch adds

- `EditorState::set_block_provider(f)`, where `f(kind, source, wrap_width) -> Option<(AnyView, height)>`.
  It is asked about every fence that has an info string and is closed. `None` leaves the fence as code.
- Layout: a fence the provider draws reserves its height on its first line and collapses the rest, the same
  way a ready mermaid block does. The caret inside the fence shows the source, as it does for mermaid.
- Paint: the returned view is overlaid on the reserved gap, the same way `![[embed]]` views are.
- `block_width`: the wrap width of the last layout, read by the overlay.

### Why

zorite-editor 0.11 has providers for Mermaid, math, images, chips and `![[embeds]]`, but none for an arbitrary
fenced block, so `rg-chart`, `rg-svg`, `rg-html` and `rg-query` could not be drawn in place (6.18.9). The
hook returns a view, not a bitmap, so a query result can be a native, interactive widget.

### Status

**Written, not compiled (D54).** The patch was produced by reading the 0.11.2 source. The owner must build it
(`cargo check -p regolith-markdown-editor-ui --features window`) and check it in the window. The patch is meant
to be offered upstream (D17(a)). When upstream ships the hook, drop this folder and the `path` dependency.

Licence of the upstream crate: MIT (see `zorite-editor-0.11.2-regolith/LICENSE`).


## Host-sync patches (D101, written 2026-11-05 after 0.3.48): patches six to nine

Applied after the five above, in this order. Checked as a chain: the pristine 0.11.2 crate plus all nine patches gives
this folder's `src/` and `API.md` exactly (the check is `patch -p1 < patches/<name>.patch` for each, from the folder
that holds `zorite-editor-0.11.2/`). Each also updates `API.md` and adds tests in `src/lib.rs`. Written, not compiled (D54).

6. `regolith-exact-load.patch` (ZG1, REQ-ED-2, INV-RT): loading keeps the text byte for byte (`normalize_loaded` is the
   identity); `set_normalize_math_on_edit(false)` stops typing and paste from rewriting `$$` forms around the edit.
7. `regolith-edit-queue.patch`: `record_edit` queues `(range, replacement)`; `take_edits()` and `has_pending_edits()`.
8. `regolith-external-edit.patch`: `apply_external_edit(range, text, cx)` changes the text with no undo step, no
   `Changed`, no queue entry, and maps this view's caret and selection through it.
9. `regolith-host-history.patch`: `set_host_history(true)` keeps no snapshots and turns Undo and Redo into
   `EditorEvent::UndoRequested` / `RedoRequested`; also `selection()` and `set_selection()`.

Why: the workspace session owns each document, its undo and its dirty state (REQ-WIN-1, REQ-WIN-2); this editor is a
per-view input and display layer fed with exact deltas (DECISIONS D101).

## Manifest change (0.4.1)

`zorite-editor-0.11.2-regolith/Cargo.toml` has its `[[example]] demo` entry commented out. The upstream example imports
`os_spellcheck`, which is part of the upstream workspace and is neither on crates.io nor a dependency here, so
`cargo test --manifest-path third_party/zorite-editor-0.11.2-regolith/Cargo.toml` failed with E0432 while building it.
`examples/demo.rs` is unchanged on disk. The patches touch only `src/` and `API.md`, so the pristine-plus-patches check
is not affected.
