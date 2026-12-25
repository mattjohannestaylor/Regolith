# Bundled fonts

CommitMonoV143 (D181): the static 400/700 Regular and Italic OTF faces from `/workspace/CommitMonoV143`, copyright (c) 2023 Eigil Nikolajsen, SIL Open Font License 1.1 in `LICENSE-CommitMono.txt`. The files are unchanged, so the reserved font name stays with them. The static cuts are used because the variable file's default instance is very light. `CommitMono` is the family name inside the static files and is the default for the interface, prose, code and print output.

CommitMono 500 (D365): `CommitMono-Medium.otf` and `CommitMono-MediumItalic.otf` are upstream's own 500 cut, with the same alternate letters and spacing as the 400 and 700 files above, so the three weights are one design. `scripts/gen_commitmono_medium.py --upstream DIR` makes them from the upstream sources (github.com/eigilnikolajsen/commit-mono, `src/fonts/fontlab/`, checksums pinned in the script); `--check` proves the bundled files are what it makes. No outline is interpolated. The licence is the same one. 500 is the default text thickness; Settings, Appearance offers 400, 500 and 700.

Inter 4.1 (Regular, Bold, Italic, Bold Italic), from https://github.com/rsms/inter/releases/tag/v4.1 (`extras/ttf`).
Copyright (c) 2016 The Inter Project Authors. SIL Open Font License 1.1: `LICENSE-Inter.txt`. The files are used
unchanged (D125). They stay in this folder because the HTML layout in `crates/render-diagrams` measures text with
Inter's own advance widths, which `scripts/gen_inter_widths.py` reads into `crates/render-diagrams/src/inter_widths.rs`.
The print writer no longer draws with Inter; it measures CommitMono's fixed 0.56em advance instead (D181).
