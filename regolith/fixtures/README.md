# fixtures

Test inputs for Gate 0 onward. See `ARCHITECTURE_AND_DESIGN.md` section 5.12 (fixtures F1 to F7) and section 7.

Generated output is never committed. Everything generated comes from `crates/testkit`, which uses
only the standard library and its own random number generator, so a fixture is a pure function of a
seed and never changes when a dependency is updated (D44).

| Fixture | What | Where it comes from |
|---|---|---|
| F1, F2, F3 | Generated notes of 50 KB, 1 MB, 5 MB, about 80 columns, the block mix of 5.12 | `testkit::notes` |
| F4 | Mixed-script text: Latin with accents, Japanese, Chinese, Korean, Arabic, Hebrew, ZWJ emoji, combining marks, Devanagari | `testkit::scripts` |
| F5 | 20 images (PNG, JPEG, WebP, AVIF, SVG), 200 to 4000 px, and a provider that answers late (50 ms to 2 s). **PNG and SVG are generated; JPEG, WebP and AVIF are listed but not yet** (D45) | `testkit::images` |
| F6 | The round-trip corpus (below) and a seeded random-edit generator with a model oracle | `f6-roundtrip/` and `testkit::roundtrip` |
| F7 | A fixed accessibility walkthrough with expected tree facts and announcements | `testkit::a11y` |

## f6-roundtrip/ is committed, and git must not touch it

Hand-written markdown, one file per row of the dialect matrix in section 3.3 (22 files, `01-` to `22-`),
plus `90-` to `98-`: negative cases (constructs inside code and HTML), edge cases, the `$$` forms that
zorite-editor rewrites (ZG1), mixed CRLF and LF, a byte order mark, invalid UTF-8, trailing whitespace,
an empty file, a file that is one newline. Their exact bytes are the point. `.gitattributes` marks the
directory `-text`, so git never converts line endings. Do not "tidy" these files in an editor that
strips trailing whitespace. Tests check the corpus against the specification's own table: add a row
to 3.3 and a testkit test fails until the corpus has a file for it.

## Commands

```
cargo run -p regolith-markdown-testkit --bin regolith-fixtures -- list
cargo run -p regolith-markdown-testkit --bin regolith-fixtures -- generate [--seed N] [--out DIR] [f1 ... f7 | all]
cargo run -p regolith-markdown-testkit --bin regolith-fixtures -- digests [--seed N] [--write]
```

`generate` writes to `fixtures/generated/` (ignored by git). `digests --write` records a digest of
every fixture in `fixtures/DIGESTS.txt`; commit that file once. A testkit test then fails if any
generator's output changes, which is what "reproducible" means in practice. Until the file exists
that one test fails on purpose, with the command to run in its message. The default seed spells
`REGOLITH` in ASCII (`0x5245474f4c495448`).

## Other directories

`commonmark/`, `gfm/`, `obsidian/`, `pathological/`, `clipboard/`, `mermaid/`, `pdf/`: placeholders for
external corpora and hand-made cases (see each README). `vaults/`: generated vaults and small hand-built
ones for integration tests; the vault generator is not written yet.
