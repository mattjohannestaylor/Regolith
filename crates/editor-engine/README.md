# regolith-markdown-editor-engine

The editor engine for Regolith (D1, D2, D68, D77, D101). This is a hard fork, not a dependency.

## Provenance

- `src/` (except `bidi/` and `syntax.rs`): zorite-editor 0.11.2 (MIT, Will Lehnertz, https://crates.io/crates/zorite-editor),
  with the ten patches in `patches/` applied in order (block provider, fold state, read-only, callout state,
  word undo, exact load, edit queue, external edit, host history, a11y: the connection point a screen reader reads
  the text through, D123). The patches are current through 0.4.0; `src/` has since diverged from upstream plus
  patches, with later Regolith changes applied directly to `src/` (for example `composition_base`, the IME commit
  range, D292), so upstream 0.11.2 plus the ten patches no longer reproduces `src/` exactly. `API.md` is the
  upstream API note as patched.
- `src/syntax.rs`: the gpui-free syntax module of zorite-markdown 0.10.1 (MIT). The reader view and its `markdown`
  dependency are not included, because Regolith does not use them.
- `src/bidi/`: gpui-bidi 0.1.1 (MIT), as the module `crate::bidi`.
- `examples/demo.rs` from upstream is not included. It imported `os_spellcheck`, which is not a dependency here.

## Licence

This crate is AGPL-3.0-or-later, as the rest of the workspace (D102, D369). The upstream MIT notices are kept in `licenses/`.

## Patches

`patches/` is the history of the changes against upstream 0.11.2 through 0.4.0, in the order they apply. It is
kept for upstreaming (D17(a)); regenerating it against the current `src/` is optional future work. The sources
here already have them applied (plus the later direct changes above), so do not apply them again.
