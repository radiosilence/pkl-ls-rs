//! The files of a workspace that no one has open.

use std::time::{Duration, Instant};

use lsp_types::{
    DidChangeWatchedFilesParams, DidChangeWatchedFilesRegistrationOptions, FileChangeType,
    FileSystemWatcher, GlobPattern, Registration, RegistrationParams,
    notification::{DidChangeConfiguration, DidChangeWatchedFiles, Notification},
    request::{InlayHintRefreshRequest, RegisterCapability, SemanticTokensRefresh},
};
use serde_json::to_value;

use super::{Server, outbox::Question};
use crate::workspace::{File, Found, PROJECT_FILE, Place, discover};

/// How long files are taken to be as they were if nothing tells of changes to them.
const PATIENCE: Duration = Duration::from_secs(2);

impl Server {
    /// Asks to be told when files or settings change.
    pub(super) fn watch(&mut self) {
        let mut registrations = Vec::new();
        if self.abilities.watches_files {
            let watcher = |glob: &str| FileSystemWatcher {
                glob_pattern: GlobPattern::String(glob.into()),
                kind: None,
            };
            let options = DidChangeWatchedFilesRegistrationOptions {
                watchers: vec![watcher("**/*.pkl"), watcher(&format!("**/{PROJECT_FILE}"))],
            };
            registrations.push(Registration {
                id: "files".into(),
                method: DidChangeWatchedFiles::METHOD.into(),
                register_options: to_value(options).ok(),
            });
        }
        if self.abilities.registers_configuration {
            registrations.push(Registration {
                id: "settings".into(),
                method: DidChangeConfiguration::METHOD.into(),
                // Most editors only tell of what is asked for by name.
                register_options: Some(serde_json::json!({ "section": "pkl" })),
            });
        }
        if !registrations.is_empty() {
            self.outbox
                .ask::<RegisterCapability>(RegistrationParams { registrations }, Question::Other);
        }
    }

    pub(super) fn files_changed(&mut self, params: DidChangeWatchedFilesParams) {
        for change in params.changes {
            self.workspace
                .refresh(&Place::from_uri(change.uri.as_str()));
            if change.typ != FileChangeType::CHANGED {
                self.found = None;
            }
        }
        self.change_everything();
    }

    /// Reads files again that changed, for an editor that does not tell when they do.
    pub(super) fn refresh_unwatched(&mut self) {
        let is_recent = self.refreshed.is_some_and(|it| it.elapsed() < PATIENCE);
        if self.abilities.watches_files || is_recent {
            return;
        }
        self.refreshed = Some(Instant::now());
        self.found = None;
        if self.workspace.refresh_written() {
            self.change_everything();
        }
    }

    /// Finds out what is in the workspace's folders, unless it is known.
    pub(super) fn found(&mut self) -> &Found {
        self.found.get_or_insert_with(|| {
            let excluded = &self.workspace.settings().excluded_directories;
            discover(self.workspace.folders(), excluded)
        })
    }

    /// Reads every module in the workspace's folders.
    pub(super) fn read_all(&mut self) {
        let modules = self.found().modules.clone();
        self.workspace.load(&modules);
    }

    /// The modules that were read and may be changed.
    pub(super) fn files(&self) -> Vec<&File> {
        let mut files = self.workspace.files();
        files.retain(|file| self.is_editable(&file.place));
        files
    }

    /// Has the editor ask again for what it shows without being asked to.
    pub(super) fn refresh_editor(&mut self) {
        if self.abilities.refreshes_tokens {
            self.outbox
                .ask::<SemanticTokensRefresh>((), Question::Other);
        }
        if self.abilities.refreshes_hints {
            self.outbox
                .ask::<InlayHintRefreshRequest>((), Question::Other);
        }
    }
}
