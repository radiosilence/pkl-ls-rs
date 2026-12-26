//! Formats Pkl source as `pkl format` does.
//!
//! Source goes through [`lexer`] and [`parser`] to a [`tree`] that keeps comments and line
//! numbers, through [`builder`] to a [`doc`] of text and possible line breaks, and through
//! [`printer`] to text. The formatter has a parser of its own because it has to refuse what
//! `pkl format` refuses, where an editor's parser carries on.

mod builder;
mod doc;
mod lexer;
mod parser;
mod printer;
mod token;
mod tree;

pub use lexer::{is_identifier, is_identifier_part};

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

/// Formats a module.
///
/// # Errors
///
/// If `source` is not valid Pkl, or is nested too deeply to format.
pub fn format(source: &str, version: GrammarVersion) -> Result<String, SyntaxError> {
    let tree = parser::parse(source)?;
    let doc = builder::build(source, &tree, version);
    Ok(printer::print(&doc, source.len()))
}
