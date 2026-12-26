//! Definitions as an editor holds on to them until it asks for more.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    syntax::Node,
    workspace::{File, Place, Workspace},
};

/// Where a definition is, or a module.
#[derive(Debug, Deserialize, Serialize)]
pub(super) struct Origin {
    uri: String,
    /// Where the definition starts, if it is not the module.
    start: Option<usize>,
}

impl Origin {
    pub fn of(file: &File, definition: Node<'_>) -> Self {
        Self {
            uri: file.place.lsp_uri(),
            start: definition.parent().map(|_| definition.start()),
        }
    }

    pub fn of_module(place: &Place) -> Self {
        Self {
            uri: place.lsp_uri(),
            start: None,
        }
    }

    /// The same for a definition that is not where it was found, as its file has other text.
    pub fn starting_at(self, start: usize) -> Self {
        Self {
            start: self.start.map(|_| start),
            ..self
        }
    }

    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }

    pub fn to_value(&self) -> Option<Value> {
        serde_json::to_value(self).ok()
    }

    /// The definition, if its module has not changed too much.
    pub fn find(self, workspace: &Workspace) -> Option<Node<'_>> {
        let module = workspace.module(&Place::from_uri(&self.uri))?.module();
        let Some(start) = self.start else {
            return Some(module);
        };
        module
            .subtree()
            .skip(1)
            .find(|node| node.start() == start && !node.kind().is_token())
    }
}
