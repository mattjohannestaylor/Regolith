//! Typed errors for the Mermaid editor model (D164, `REQ-DGM-6`).

use std::fmt;

use mermaid_rs_renderer::ParseError;

/// What went wrong, in a form the GPUI view can switch on without parsing prose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The Mermaid source is not a diagram the renderer can parse.
    Syntax,
    /// This diagram kind has no representation for the requested edit.
    Unsupported,
    /// The named node, edge or property is not in the diagram.
    NotFound,
    /// The edit is well-formed but cannot be applied (duplicate id, empty key, ...).
    InvalidEdit,
    /// The renderer panicked or produced unusable data; not the author's fault.
    Internal,
}

/// An error with an optional 1-based line and column, suitable for an editor diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorError {
    pub kind: ErrorKind,
    pub message: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

impl EditorError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            line: None,
            column: None,
        }
    }

    pub fn at(mut self, line: u32, column: u32) -> Self {
        self.line = Some(line);
        self.column = Some(column);
        self
    }

    pub fn syntax(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Syntax, message)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Unsupported, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::NotFound, message)
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InvalidEdit, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Internal, message)
    }

    /// Carry the renderer's typed diagnostic across with its position intact.
    pub(crate) fn from_parse_error(err: ParseError) -> Self {
        match err {
            ParseError::UnexpectedToken {
                line,
                col,
                found,
                expected,
            } => Self::syntax(format!(
                "unexpected token '{found}' at {line}:{col}; expected {expected}"
            ))
            .at(line, col),
            ParseError::UnclosedSubgraph { opened_at } => {
                let mut error =
                    Self::syntax(format!("unclosed subgraph opened at line {opened_at}"));
                error.line = Some(opened_at);
                error
            }
            ParseError::InvalidDirective {
                line,
                col,
                directive,
                reason,
            } => Self::syntax(format!(
                "invalid directive '{directive}' at {line}:{col}: {reason}"
            ))
            .at(line, col),
            other => Self::syntax(other.to_string()),
        }
    }
}

impl fmt::Display for EditorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.line, self.column) {
            (Some(line), Some(column)) => write!(f, "{}:{}: {}", line, column, self.message),
            (Some(line), None) => write!(f, "line {}: {}", line, self.message),
            _ => write!(f, "{}", self.message),
        }
    }
}

impl std::error::Error for EditorError {}
