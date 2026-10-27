# OCR test images

Images with known text from the Tesseract project's test data. The originals are TIFF; they were converted to PNG
unchanged in content (pixel for pixel) because the media crate reads PNG. `NAME.truth.txt` is the project's own text
for `NAME.png`.

| file | truth | what it is |
|---|---|---|
| phototest.png | phototest.truth.txt (the project's `phototest.gold.txt`) | English page photographed |
| eurotext.png | eurotext.truth.txt | European languages with accents. Version 1 ships English only (D58); kept for later |
| HelloGoogle.png | none | a short English line; checks only that an engine finds words |

- Source: https://github.com/tesseract-ocr/test, commit `232ff181c66516116ec0e84c4963f70de15050fd`, folder `testing/`
- Licence: Apache-2.0 (`TESSERACT-LICENSE.txt`)
- Used by `crates/media/tests/acceptance.rs` (the files decode and have known text) and, once an engine is
  integrated, by REQ-OCR-2 (word recall).
