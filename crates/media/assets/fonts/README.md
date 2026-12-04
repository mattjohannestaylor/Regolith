# Bundled font for image text annotations

`CommitMono-Regular.otf` is a copy of the interface face in `crates/app-ui/assets/fonts/` (CommitMonoV143,
static 400, D181). Text annotations in `crates/media/src/text.rs` compile it in and read its glyph outlines with
`ttf-parser`, so an annotation uses the same typeface as the note and its golden image cannot change with the fonts
installed on the machine.

The file is unchanged; the reserved font name stays with it. Copyright (c) 2023 Eigil Nikolajsen
(eigi0088@gmail.com), SIL Open Font License 1.1 — the full text is `LICENSE-CommitMono.txt` beside it. When the
interface face is updated, copy the new file here in the same change.
