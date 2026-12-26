//! Telling the editor of problems.

use lsp_types::{Diagnostic, PublishDiagnosticsParams, notification::PublishDiagnostics};

use super::Server;
use crate::features::Request;

/// The problems that the editor was last told of in a document.
pub(super) type Published = Vec<Diagnostic>;

impl Server {
    /// Looks for the problems of one document that has some that may not be known.
    pub(super) fn check_next(&mut self) {
        let Some(place) = self.stale.shift_remove_index(0) else {
            return;
        };
        let (Some(uri), Some(file)) = (self.open.get(&place), self.workspace.known(&place)) else {
            return;
        };
        let problems = Request::new(&self.workspace, file, &self.client).diagnostics();
        // They are not known if the document changed, as an editor moves what it shows with it.
        if self.published.get(&place) == Some(&problems) {
            return;
        }
        let params = PublishDiagnosticsParams::new(uri.clone(), problems.clone(), file.version);
        self.outbox.notify::<PublishDiagnostics>(params);
        self.published.insert(place, problems);
    }
}
