# Official Mermaid examples

Every example is a fenced `mermaid` or `mermaid-example` block taken unchanged from the syntax pages of the
Mermaid documentation (`packages/mermaid/src/docs/syntax/*.md`), file `NAME-NNN.mmd` being the NNN-th block of
the page `NAME.md`.

- Source: https://github.com/mermaid-js/mermaid, commit `f784532f825151beb945c7b9dc0f9a9c408e2a60`
- Licence: MIT, Copyright (c) 2014 - 2022 Knut Sveidqvist (the full text is in the Mermaid repository)
- Used by `crates/render-diagrams/tests/mermaid_corpus.rs` (REQ-DGM-5), which needs `--features mermaid`
- `baseline.txt` records what the renderer did with each example when it was last accepted; `tags.txt` records
  the human judgement. The owner chose to use only the official examples (2026-10-25).
