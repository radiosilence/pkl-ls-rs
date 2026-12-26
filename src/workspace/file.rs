//! One module's source.

use std::time::SystemTime;

use lsp_types::{Position, Range};

use super::Place;
use crate::syntax::{Encoding, FileId, Kind, LineIndex, Node, Tree};

pub struct File {
    pub place: Place,
    pub tree: Tree,
    pub lines: LineIndex,
    /// The version of the text that an editor has open, if one does.
    pub version: Option<i32>,
    /// What the module is called if it does not say.
    pub default_name: Box<str>,
    /// When the file on disk that this was read from was written.
    pub(super) written: Option<SystemTime>,
}

impl File {
    pub(super) fn new(id: FileId, place: Place, tree: Tree, version: Option<i32>) -> Self {
        let tree = tree.of(id);
        let lines = LineIndex::new(tree.text());
        let default_name = place
            .uri()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .replace(".pkl", "")
            .into();
        Self {
            place,
            tree,
            lines,
            version,
            default_name,
            written: None,
        }
    }

    pub fn id(&self) -> FileId {
        self.tree.file()
    }

    pub fn text(&self) -> &str {
        self.tree.text()
    }

    pub fn module(&self) -> Node<'_> {
        self.tree.root()
    }

    pub fn is_stdlib(&self) -> bool {
        matches!(self.place, Place::Stdlib(_))
    }

    /// Whether an editor may change this.
    pub fn is_editable(&self) -> bool {
        matches!(self.place, Place::Disk(_) | Place::Unknown(_))
    }

    /// The module's whole name.
    pub fn module_name(&self) -> &str {
        let clause = self.module().module_clause();
        clause
            .and_then(|clause| clause.child_of(Kind::QualifiedIdentifier))
            .map_or(&*self.default_name, Node::text)
    }

    /// The last part of the module's name.
    pub fn short_name(&self) -> &str {
        let name = self.module_name();
        name.rsplit('.').next().unwrap_or(name)
    }

    pub fn range(&self, range: std::ops::Range<usize>, encoding: Encoding) -> Range {
        self.lines.range(self.text(), range, encoding)
    }

    pub fn position(&self, offset: usize, encoding: Encoding) -> Position {
        self.lines.position(self.text(), offset, encoding)
    }

    pub fn offset(&self, position: Position, encoding: Encoding) -> usize {
        self.lines.offset(self.text(), position, encoding)
    }
}
