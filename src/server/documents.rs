//! What the editor tells of without being asked: documents, folders and settings that change.

use std::path::PathBuf;

use anyhow::Result;
use lsp_server::{ErrorCode, Notification, RequestId};
use lsp_types::{
    DidChangeConfigurationParams, DidChangeTextDocumentParams, DidChangeWorkspaceFoldersParams,
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, DidSaveTextDocumentParams,
    PublishDiagnosticsParams, TextDocumentContentChangeEvent, Url,
    notification::{
        Cancel, DidChangeConfiguration, DidChangeTextDocument, DidChangeWatchedFiles,
        DidChangeWorkspaceFolders, DidCloseTextDocument, DidOpenTextDocument, DidSaveTextDocument,
        Notification as _, PublishDiagnostics,
    },
};

use super::{Server, directory};
use crate::{
    syntax::{Encoding, LineIndex},
    workspace::Place,
};

impl Server {
    pub(super) fn notice(&mut self, notification: Notification) {
        let method = notification.method.clone();
        if let Err(error) = self.try_notice(notification) {
            tracing::warn!(method, "cannot take a notification: {error:#}");
        }
    }

    fn try_notice(&mut self, notification: Notification) -> Result<()> {
        let Notification { method, params } = notification;
        match method.as_str() {
            DidOpenTextDocument::METHOD => {
                let DidOpenTextDocumentParams { text_document: it } =
                    serde_json::from_value(params)?;
                self.open(it.uri, it.text, it.version);
            }
            DidChangeTextDocument::METHOD => {
                let params: DidChangeTextDocumentParams = serde_json::from_value(params)?;
                let document = params.text_document;
                let place = self.client.place(&document.uri);
                self.change(place, params.content_changes, document.version);
            }
            DidCloseTextDocument::METHOD => {
                let params: DidCloseTextDocumentParams = serde_json::from_value(params)?;
                self.close(params.text_document.uri);
            }
            DidSaveTextDocument::METHOD => {
                let params: DidSaveTextDocumentParams = serde_json::from_value(params)?;
                let place = self.client.place(&params.text_document.uri);
                self.saved(&place);
            }
            DidChangeWatchedFiles::METHOD => {
                self.files_changed(serde_json::from_value(params)?);
            }
            DidChangeWorkspaceFolders::METHOD => {
                let DidChangeWorkspaceFoldersParams { event } = serde_json::from_value(params)?;
                let removed: Vec<_> = event.removed.iter().map(|it| directory(&it.uri)).collect();
                let added = event.added.iter().filter_map(|it| directory(&it.uri));
                let folders = self.workspace.folders().iter().cloned();
                let mut folders: Vec<PathBuf> = folders
                    .filter(|folder| !removed.contains(&Some(folder.clone())))
                    .collect();
                for folder in added {
                    if !folders.contains(&folder) {
                        folders.push(folder);
                    }
                }
                self.set_folders(folders);
                self.ask_for_settings();
            }
            DidChangeConfiguration::METHOD if self.abilities.has_configuration => {
                self.ask_for_settings();
            }
            DidChangeConfiguration::METHOD => {
                let params: DidChangeConfigurationParams = serde_json::from_value(params)?;
                self.take_all_settings(&params.settings);
            }
            Cancel::METHOD => {
                let id: RequestId = serde_json::from_value(params["id"].clone())?;
                if let Some(at) = self.waiting.iter().position(|it| it.request.id == id) {
                    self.waiting.remove(at);
                    let message = "The request was cancelled.".to_owned();
                    self.outbox
                        .answer(id, Err((ErrorCode::RequestCanceled, message)));
                }
            }
            _ => tracing::debug!(method, "nothing to do for a notification"),
        }
        Ok(())
    }

    fn open(&mut self, uri: Url, text: String, version: i32) {
        let place = self.client.place(&uri);
        if !self.is_editable(&place) {
            // Its text is known, and is not for the editor to change.
            return;
        }
        self.open.insert(place.clone(), uri);
        let folders = self.workspace.folders();
        if let Place::Disk(path) = &place
            && !folders.iter().any(|folder| path.starts_with(folder))
        {
            self.find_readers();
        }
        self.workspace.set_text(place.clone(), text, version);
        self.workspace.retry_failed();
        self.changed(&place);
        self.offer_sync();
    }

    /// Whether what is at a place is for the user to edit.
    pub(super) fn is_editable(&self, place: &Place) -> bool {
        match place {
            Place::Disk(path) => {
                let copies = self.client.copies.as_ref();
                !copies.is_some_and(|copies| copies.has(path))
            }
            Place::Unknown(_) => true,
            _ => false,
        }
    }

    fn change(&mut self, place: Place, changes: Vec<TextDocumentContentChangeEvent>, version: i32) {
        let Some(file) = self
            .workspace
            .known(&place)
            .filter(|_| self.open.contains_key(&place))
        else {
            return;
        };
        let text = apply(file.text(), changes, self.client.encoding);
        self.workspace.set_text(place.clone(), text, version);
        self.changed(&place);
    }

    fn close(&mut self, uri: Url) {
        let place = self.client.place(&uri);
        if self.open.shift_remove(&place).is_none() {
            return;
        }
        self.stale.shift_remove(&place);
        self.published.remove(&place);
        self.outbox
            .notify::<PublishDiagnostics>(PublishDiagnosticsParams::new(uri, Vec::new(), None));
        self.workspace.close(&place);
        self.change_everything();
    }

    /// Has the problems of every open document looked for again, those of one of them first.
    fn changed(&mut self, place: &Place) {
        self.stale.shift_remove(place);
        self.stale.shift_insert(0, place.clone());
        self.published.remove(place);
        self.stale.extend(self.open.keys().cloned());
    }

    /// Has everything looked at again that was made of more than one document.
    pub(super) fn change_everything(&mut self) {
        self.stale.extend(self.open.keys().cloned());
        self.refresh_editor();
    }
}

/// A document's text after changes to it, each of which is to what the one before left.
fn apply(text: &str, changes: Vec<TextDocumentContentChangeEvent>, encoding: Encoding) -> String {
    let mut text = text.to_owned();
    for change in changes {
        let Some(range) = change.range else {
            text = change.text;
            continue;
        };
        let lines = LineIndex::new(&text);
        let start = lines.offset(&text, range.start, encoding);
        let end = lines.offset(&text, range.end, encoding).max(start);
        text.replace_range(start..end, &change.text);
    }
    text
}

#[cfg(test)]
mod tests {
    use lsp_types::{Position, Range};

    use super::*;

    #[test]
    fn a_change_is_to_what_the_one_before_it_left() {
        let change = |start, end, text: &str| TextDocumentContentChangeEvent {
            range: Some(Range::new(Position::new(0, start), Position::new(0, end))),
            range_length: None,
            text: text.into(),
        };
        let changes = vec![change(0, 1, "é\nb"), change(0, 1, ""), change(0, 0, "c")];
        assert_eq!(apply("a!", changes, Encoding::Utf16), "c\nb!");
        let whole = TextDocumentContentChangeEvent {
            range: None,
            range_length: None,
            text: "new".into(),
        };
        assert_eq!(
            apply("old", vec![whole, change(9, 9, "er")], Encoding::Utf16),
            "newer"
        );
    }
}
