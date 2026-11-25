# Bundled fonts

CommitMonoV143 (D181): the static 400/700 Regular and Italic OTF faces from `/workspace/CommitMonoV143`,
copyright (c) 2023 Eigil Nikolajsen (eigi0088@gmail.com), SIL Open Font License 1.1 in
`LICENSE-CommitMono.txt`. The files are unchanged, so the reserved font name stays with them. The static
cuts are used because the variable file's default instance is very light. `CommitMono` is the family
name inside the static files and is the default for the interface, prose, code and print output.

Inter 4.1 (Regular, Bold, Italic, Bold Italic), from https://github.com/rsms/inter/releases/tag/v4.1 (`extras/ttf`).
Copyright (c) 2016 The Inter Project Authors. SIL Open Font License 1.1: `LICENSE-Inter.txt`. The files are used
unchanged (D125). They stay in this folder because the HTML layout in `crates/render-diagrams` measures text with
Inter's own advance widths, which `scripts/gen_inter_widths.py` reads into `crates/render-diagrams/src/inter_widths.rs`.
The print writer no longer draws with Inter; it measures CommitMono's fixed 0.56em advance instead (D181).
