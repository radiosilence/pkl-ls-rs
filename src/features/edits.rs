//! Changes as an editor takes them.

use lsp_types::{
    DocumentChanges, OneOf, OptionalVersionedTextDocumentIdentifier, TextDocumentEdit, TextEdit,
    WorkspaceEdit,
};

use super::Request;
use crate::{edit::Edit, workspace::File};

impl<'a> Request<'a> {
    pub(super) fn text_edit(&self, file: &File, edit: &Edit) -> TextEdit {
        TextEdit::new(self.range(file, edit.range.clone()), edit.text.clone())
    }

    /// Changes to any number of files, those to one file in any order.
    pub(super) fn workspace_edit(
        &self,
        edits: impl IntoIterator<Item = (&'a File, Edit)>,
    ) -> WorkspaceEdit {
        let mut by_file: Vec<(&File, Vec<TextEdit>)> = Vec::new();
        for (file, edit) in edits {
            let edit = self.text_edit(file, &edit);
            match by_file.iter_mut().find(|(own, _)| own.id() == file.id()) {
                Some((_, edits)) => edits.push(edit),
                None => by_file.push((file, vec![edit])),
            }
        }
        if !self.client.versioned_edits {
            let changes = by_file
                .into_iter()
                .filter_map(|(file, edits)| Some((self.client.url(file)?, edits)));
            return WorkspaceEdit::new(changes.collect());
        }
        let changes = by_file.into_iter().filter_map(|(file, edits)| {
            Some(TextDocumentEdit {
                text_document: OptionalVersionedTextDocumentIdentifier {
                    uri: self.client.url(file)?,
                    version: file.version,
                },
                edits: edits.into_iter().map(OneOf::Left).collect(),
            })
        });
        WorkspaceEdit {
            document_changes: Some(DocumentChanges::Edits(changes.collect())),
            ..WorkspaceEdit::default()
        }
    }
}
