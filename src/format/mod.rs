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
use token::TokenKind;
use tree::NodeKind;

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
/// If `source` is not valid Pkl, is nested too deeply to format, or would mean something else once
/// formatted.
pub fn format(source: &str, version: GrammarVersion) -> Result<String, SyntaxError> {
    let tree = parser::parse(source)?;
    let doc = builder::build(source, &tree, version);
    let formatted = printer::print(&doc, source.len());
    keep_comparisons(&tree, &formatted)?;
    Ok(formatted)
}

/// Refuses output in which `a < b > (c)` has become a call with type arguments, or the reverse:
/// only where the lines break tells the two apart.
fn keep_comparisons(tree: &tree::Tree, formatted: &str) -> Result<(), SyntaxError> {
    let less = |tree: &tree::Tree| {
        let is_less = |node: &&tree::Node| node.kind == NodeKind::Operator(TokenKind::Less);
        let mut found = tree.nodes.iter().filter(is_less);
        (found.next().map(|node| node.span), found.count())
    };
    let (Some(first), others) = less(tree) else {
        return Ok(());
    };
    let (first_after, others_after) = less(&parser::parse(formatted)?);
    if first_after.is_some() && others == others_after {
        return Ok(());
    }
    Err(SyntaxError {
        message: "Formatting would turn a comparison into type arguments. Put it in parentheses."
            .to_owned(),
        start: first.start,
        end: first.end,
    })
}
