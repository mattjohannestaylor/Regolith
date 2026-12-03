//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_ocr_2_fixture_images_meet_the_recall_threshold_for_supported_languages() {
    pending(
        "REQ-OCR-2",
        r##"Fixture images and PDFs with known text meet a word-recall threshold (`word_recall` in the contract) for every supported Latin-script language. PARTLY DONE: the `ocrs` engine is real and wired into the window; the models are installed by `scripts/fetch_ocr_models.py` (CC-BY-SA-4.0 data, not in the repository) and the app finds them by default; `fixtures/ocr/hello.gray` reads back exactly as `REGOLITH OCR TEST`, and both the extract acceptance test and the window's `ocr` XTEST scenario are real tests, not skipped, when the models are installed. NOT MET: accented French and German. Measured here with the published English models, French recall was 0.25 (`?T? ? LA PLAGE, CR?ME BR?L?E, CA VA`) and German 0.17 (`GR?SSE AUS K?LN, GR?SSE, ?PFEL, ?L`): the recognition model has no accented glyphs and emits `?`. Version 1 ships English only (D58), so this is the supported set today; accented fixtures can be added when a multilingual model exists. To close this stub: supply or train a multilingual recognition model and record the measured recall per language. REQ-OCR-2, D90."##,
    );
}
