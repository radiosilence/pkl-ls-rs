//! Formats Pkl source as `pkl format` does.

/// Which version of Pkl's grammar the output is written for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GrammarVersion {
    /// Pkl 0.25 to 0.29.
    V1,
    /// Pkl 0.30 and later, which allows a trailing comma.
    #[default]
    V2,
}

/// Why source cannot be formatted, and the bytes that are at fault.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct SyntaxError {
    pub message: String,
    pub start: usize,
    pub end: usize,
}
