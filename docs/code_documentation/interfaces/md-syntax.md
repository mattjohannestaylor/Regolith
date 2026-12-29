# md-syntax contract

Requirements: the marker contract (5.4), REQ-LNK-5, REQ-LNK-6, REQ-LNK-7, REQ-TBL-1; Appendix A.
Code: `crates/md-syntax/src/contract.rs`. Tests: `crates/md-syntax/tests/acceptance.rs`.

## Two tiers (D3)

| Tier | Entry point | Used by | Properties |
|---|---|---|---|
| Editor | `parse(text, options) -> SyntaxService` | editor-core, md-transforms | incremental, error tolerant, marker contract |
| Index and export | `scan(text) -> NoteScan` | vault-core, index | one shot, strict, no incrementality |

They are kept in agreement by the shared corpus F6. `scan` takes a `&str` so that vault-core
(which does not depend on text-buffer) can use it.

## The marker contract, as tested

Every node has `range`, `content_range`, `open_markers`, `close_markers`, an optional
`substitution`, `attrs`, `parent` and `children`. The tests pin these conventions:

- A **block's range excludes its final line break.**
- A **block marker's range includes the space after it**: `# ` is `0..2`, `- ` is `0..2`, `12. ` is `0..4`.
- A **link's closing marker is `](url)`**; an image's opening marker is `![`.
- A **setext heading's underline is a closing marker**.
- A **fenced code block's content range includes the last line's break**; the fences are markers.
- A **callout is a `Callout` node, not also a `BlockQuote`**.
- A **task item has a child `TaskCheckbox`** with its own range and substitution. The `ListItem`'s
  substitution is the bullet glyph only (the spec has one substitution per node).
- **Ids are positions in document order**, so two equal trees have equal ids. That is what lets the
  differential test compare an incrementally updated tree with a fresh parse node by node (R6).
- Mermaid fences, `base` fences and plugin blocks are `CodeBlock`s; the caller decides from the language. `BLOCK_KINDS` is the closed registry of recognised block kinds: `mermaid`, `rg-svg`, `rg-html`, `rg-chart`, `rg-query` and `base`. `block_kind` lower-cases the language, `base extra` recognises `base` with `extra_words`, and any unregistered language returns `None`.

Invariants checked on the whole corpus: ranges inside the text and on character boundaries; content
inside range; open markers before the content, close markers after it; children inside the parent,
in order, without overlap; the root covers the text; `deepest_node_at` returns the innermost node.

## Frontmatter values

`PropertyValue` keeps all-text lists as `List(Vec<String>)` for API compatibility and uses `TypedList(Vec<PropertyValue>)` when a flow list such as `[1, true, "a"]` or a block list contains a non-text item (numbers, booleans, dates, nested values). Flow list splitting respects quotes, escaped characters inside double quotes, doubled single quotes, and nested brackets/braces. Scalar properties parse booleans, dates and date-times, numbers and quoted or plain text; unsupported shapes stay as `Other` raw text. Scalars used in a `TypedList` keep their typed `PropertyValue` form.

## The scanner `[A]`

External URLs are not links. Markdown link targets are URL-decoded (`a%20b.md` becomes `a b.md`,
`<My Note.md>` becomes `My Note.md`). The alias of an embed is its size text (`300`, `300x200`).
`[[Note#A#B]]` has a heading path `["A","B"]`; `^id` is a block fragment; `page=3` is a page. Callout
types are lower-cased. Tags may contain Unicode letters. Properties carry the exact line span of
their key, so a targeted edit replaces one key and nothing else (5.8). A `base` fence is discovered
by `find_blocks` like the other registered kinds and the editor decorates it as a block widget when
the caret is outside it.

Nothing inside code, math, comments or HTML is recognized (A.9). The corpus file
`90-negative-contained.md` is the test for that, for both tiers.
