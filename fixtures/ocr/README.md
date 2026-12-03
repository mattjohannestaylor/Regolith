# OCR fixtures and models

`hello.png` is a 900 by 220 grayscale image that says **REGOLITH OCR TEST** on a white background. It
is the fixture for the `ocrs` engine's acceptance test (`req_ocr_2_harness_reads_fixture_text_when_models_are_given`)
and for the window's `ocr` XTEST scenario.

`hello.gray` is the same image as raw 8-bit grayscale samples, row-major, no header: the form
`OcrImage` takes. It is derived from the PNG, never edited by hand:

```
magick fixtures/ocr/hello.png -depth 8 -colorspace Gray gray:fixtures/ocr/hello.gray
```

The PNG is the source of truth; if it changes, regenerate the `.gray` from it. The test asserts the
file is exactly 900 * 220 bytes, so a wrong conversion is a failure rather than a silent difference.

## The models

`ocrs` needs two model files, about 12 MB together. They are CC-BY-SA-4.0 data published by the
[`ocrs` project](https://github.com/robertknight/ocrs) (trained on HierText, CC-BY-SA 4.0), so they
are not committed here. Install them once with:

```
python3 scripts/fetch_ocr_models.py
```

That checks the SHA-256 of the exact files this repository was tested with and writes them to
`~/.local/state/regolith/models/` (or `$XDG_STATE_HOME/regolith/models/`), which the app reads by
default. `--check` verifies without downloading, `--print-env` prints the
`REGOLITH_OCR_DET` / `REGOLITH_OCR_REC` exports for another location, and `--dest DIR` installs
somewhere else.

Without the models the app still starts and the OCR tab says how to install them; it never falls
back to another engine.
