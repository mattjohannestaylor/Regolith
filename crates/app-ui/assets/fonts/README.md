# Bundled font

Inter 4.1 (Regular, Bold, Italic, Bold Italic), from https://github.com/rsms/inter/releases/tag/v4.1 (`extras/ttf`).
Copyright (c) 2016 The Inter Project Authors. SIL Open Font License 1.1: `LICENSE-Inter.txt`. The files are used
unchanged, so the reserved font name stays with them (D125).

The HTML layout in `crates/render-diagrams` measures text with Inter's own advance widths, which
`scripts/gen_inter_widths.py` reads from these files into `crates/render-diagrams/src/inter_widths.rs`.
