//! What an editor can ask about a module.

mod calls;
mod completion;
mod definition;
mod diagnostics;
mod edits;
mod formatting;
mod hierarchy;
mod hints;
mod hover;
mod implement;
mod links;
mod markdown;
mod moves;
mod origin;
mod references;
mod rename;
mod signature;
mod signature_help;
mod structure;
mod subject;
mod symbols;
mod tokens;

use std::ops::Range;

use lsp_types::Url;

use crate::{
    analysis::Analysis,
    syntax::{Encoding, Kind, Node},
    workspace::{File, Workspace},
};

pub use completion::resolve_completion;
pub use diagnostics::DOWNLOAD_PACKAGE;
pub use moves::{Move, follow_moves};
pub use references::{Mention, Role};
pub use rename::RenameError;
pub use subject::{Subject, Target};
pub use symbols::workspace_symbols;
pub use tokens::legend;

/// What an editor can do, and how it wants to be answered.
#[derive(Clone, Debug, Default)]
pub struct Client {
    pub encoding: Encoding,
    /// Whether links in documentation run `pkl.open.file` in the editor. They are URIs otherwise.
    pub opens_files_by_command: bool,
    /// Whether text to insert can say where the caret goes next.
    pub snippets: bool,
    /// Whether edits can say which version of a document they are for.
    pub versioned_edits: bool,
}

/// A module that is asked about.
pub struct Request<'a> {
    pub analysis: Analysis<'a>,
    pub file: &'a File,
    pub client: &'a Client,
}

impl<'a> Request<'a> {
    pub fn new(workspace: &'a Workspace, file: &'a File, client: &'a Client) -> Self {
        Self {
            analysis: Analysis::new(workspace, file),
            file,
            client,
        }
    }

    fn range(&self, file: &File, range: Range<usize>) -> lsp_types::Range {
        file.range(range, self.client.encoding)
    }

    fn offset(&self, position: lsp_types::Position) -> usize {
        self.file.offset(position, self.client.encoding)
    }
}

/// The URI that an editor opens a file by.
pub fn url(file: &File) -> Option<Url> {
    Url::parse(&file.place.lsp_uri()).ok()
}

/// The part of a definition that names it, which for a module that does not say its name is its
/// start.
pub fn name_range(definition: Node<'_>) -> Range<usize> {
    if let Some(name) = definition.identifier() {
        return name.range();
    }
    if let Some(clause) = definition.module_clause() {
        let name = clause.child_of(Kind::QualifiedIdentifier);
        return name.unwrap_or(clause).range();
    }
    let start = definition.start();
    match definition.parent() {
        Some(_) => definition.range(),
        None => start..start,
    }
}
