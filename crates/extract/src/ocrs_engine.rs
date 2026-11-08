//! The `ocrs` OCR engine (REQ-OCR-2, D88, D90). Pure Rust, CPU only.
//!
//! Release scope is Latin script (D8). The engine reads whatever language code it is given as Latin script; its
//! accuracy on accented characters is untested (REQ-OCR-2). The two model files (`.rten`) are not in the repository.
//! They are loaded from paths the caller gives, and a missing file is reported by name, before any text is read.

use std::path::Path;

use crate::contract::{ExtractError, OcrEngine, OcrImage};

/// The `ocrs` engine with its detection and recognition models loaded.
pub struct OcrsEngine {
    engine: ocrs::OcrEngine,
}

// The engine is shared between worker threads (`OcrEngine: Send + Sync`). This line fails to compile if the
// engine is not thread-safe, which is the place to find out.
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<OcrsEngine>();
};

impl OcrsEngine {
    /// Load both models from files and build the engine. A missing or unreadable file is an error that names it.
    pub fn load(detection: &Path, recognition: &Path) -> Result<OcrsEngine, ExtractError> {
        let detection_model = load_model(detection, "detection")?;
        let recognition_model = load_model(recognition, "recognition")?;
        let engine = ocrs::OcrEngine::new(ocrs::OcrEngineParams {
            detection_model: Some(detection_model),
            recognition_model: Some(recognition_model),
            ..Default::default()
        })
        .map_err(|e| ExtractError::Engine(format!("the ocrs engine did not start: {e}")))?;
        Ok(OcrsEngine { engine })
    }
}

/// Read one model file. The file has to exist first, so the error says where to put it.
fn load_model(path: &Path, what: &str) -> Result<rten::Model, ExtractError> {
    if !path.is_file() {
        return Err(ExtractError::Io(format!(
            "the {what} model is not at {}; ocrs needs its .rten model files (see the OCR settings)",
            path.display()
        )));
    }
    rten::Model::load_file(path).map_err(|e| {
        ExtractError::Engine(format!(
            "the {what} model at {} did not load: {e}",
            path.display()
        ))
    })
}

impl OcrEngine for OcrsEngine {
    fn name(&self) -> String {
        "ocrs".to_string()
    }

    fn languages(&self) -> Vec<String> {
        // Latin script. The codes are the ones the settings use; accented languages are untested (REQ-OCR-2).
        vec!["en".to_string()]
    }

    fn recognize(&self, image: &OcrImage, _languages: &[String]) -> Result<String, ExtractError> {
        let pixels = (image.width as usize).checked_mul(image.height as usize);
        if image.width == 0 || image.height == 0 || pixels != Some(image.gray.len()) {
            return Err(ExtractError::Unsupported(
                "the image's pixel count does not match its size".to_string(),
            ));
        }
        let source = ocrs::ImageSource::from_bytes(&image.gray, (image.width, image.height))
            .map_err(|e| ExtractError::Unsupported(format!("ocrs cannot read this image: {e}")))?;
        let input = self
            .engine
            .prepare_input(source)
            .map_err(|e| ExtractError::Engine(e.to_string()))?;
        self.engine
            .get_text(&input)
            .map_err(|e| ExtractError::Engine(e.to_string()))
    }
}
