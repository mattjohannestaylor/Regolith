//! Errors returned by the draw.io document engine.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

use std::fmt;

/// Everything that can go wrong while reading, editing or drawing a draw.io document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DrawioError {
    /// The input bytes are not valid UTF-8.
    Encoding(String),
    /// The XML is malformed, uses a forbidden declaration or cannot be tokenised.
    Xml(String),
    /// The file or page uses a shape or container we do not support as input.
    Unsupported(String),
    /// A compressed page or embedded SVG `content` attribute could not be decoded.
    Codec(String),
    /// A resource limit was exceeded.
    Limit(String),
    /// The document is structurally invalid (duplicate ids, broken references).
    Damaged(String),
    /// An edit referred to a target that does not exist or cannot be changed.
    InvalidEdit(String),
    /// Rendering refused the page.
    Render(String),
}

impl DrawioError {
    /// A short, stable category for log lines and tests.
    pub fn category(&self) -> &'static str {
        match self {
            DrawioError::Encoding(_) => "encoding",
            DrawioError::Xml(_) => "xml",
            DrawioError::Unsupported(_) => "unsupported",
            DrawioError::Codec(_) => "codec",
            DrawioError::Limit(_) => "limit",
            DrawioError::Damaged(_) => "damaged",
            DrawioError::InvalidEdit(_) => "edit",
            DrawioError::Render(_) => "render",
        }
    }
}

impl fmt::Display for DrawioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DrawioError::Encoding(m) => write!(f, "not valid UTF-8 ({m})"),
            DrawioError::Xml(m) => write!(f, "malformed XML ({m})"),
            DrawioError::Unsupported(m) => write!(f, "unsupported draw.io content ({m})"),
            DrawioError::Codec(m) => write!(f, "could not unpack a compressed page ({m})"),
            DrawioError::Limit(m) => write!(f, "the file is too large ({m})"),
            DrawioError::Damaged(m) => write!(f, "the draw.io file is damaged ({m})"),
            DrawioError::InvalidEdit(m) => write!(f, "the edit is not valid ({m})"),
            DrawioError::Render(m) => write!(f, "the page could not be drawn ({m})"),
        }
    }
}

impl std::error::Error for DrawioError {}

pub type Result<T> = std::result::Result<T, DrawioError>;
