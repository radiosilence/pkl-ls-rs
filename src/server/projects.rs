//! Keeping up with the projects of the workspace.

use std::path::{Path, PathBuf};

use lsp_server::RequestId;
use lsp_types::{
    MessageType, NumberOrString, ProgressParams, ProgressParamsValue, WorkDoneProgress,
    WorkDoneProgressBegin, WorkDoneProgressCreateParams, WorkDoneProgressEnd,
    notification::Progress, request::WorkDoneProgressCreate,
};
use rustc_hash::FxHashSet;

use super::{Server, configuration::CLI_PATH, outbox::Question};
use crate::{
    sync::{Cli, CliError, Synced},
    workspace::{PROJECT_FILE, PackageUri, Place},
};

const PROGRESS: &str = "pkl.syncProjects";
const OFFER: &str = "Sync Projects";

const NO_CLI: &str = "Could not find Pkl CLI in PATH.\n\n\
    To enable richer language features, first install the Pkl CLI: \
    https://pkl-lang.org/main/current/pkl-cli/index.html#installation.";

/// How far the editor and Pkl agree about projects.
#[derive(Default)]
pub(super) struct Sync {
    is_running: bool,
    /// Who asked for it.
    asked_by: Vec<RequestId>,
    /// The directories of projects that the user was told are not synced, unless syncing failed
    /// since.
    offered: FxHashSet<PathBuf>,
    is_cli_missing: bool,
}

impl Server {
    /// Whether a project was synced when its `PklProject` file said the same.
    fn is_synced(&self, directory: &Path, text: &str) -> bool {
        let project = self.workspace.project(directory);
        project.is_some_and(|project| project.text == text)
    }

    /// Offers to sync the projects of the open documents that are not, once for each.
    pub(super) fn offer_sync(&mut self) {
        // Whether there is a `pkl` to do it with depends on the settings.
        if !self.has_settings {
            return;
        }
        let unsynced: Vec<_> = self
            .open
            .keys()
            .filter_map(|place| self.workspace.project_directory(place))
            .filter(|directory| self.is_in_folders(directory))
            .filter(|directory| {
                let text = std::fs::read_to_string(directory.join(PROJECT_FILE));
                text.is_ok_and(|text| !self.is_synced(directory, &text))
            })
            .collect();
        let mut is_new = false;
        for directory in unsynced {
            is_new |= self.sync.offered.insert(directory);
        }
        if !is_new {
            return;
        }
        if self.workspace.settings().cli.is_some() {
            self.outbox
                .offer("Project is out of sync.", OFFER, Question::Sync);
        } else {
            self.miss_cli();
        }
    }

    /// Says that there is no `pkl`, but only once.
    fn miss_cli(&mut self) {
        if std::mem::replace(&mut self.sync.is_cli_missing, true) {
            return;
        }
        let message = "Pkl CLI is not configured and not found in PATH.";
        self.offer_setting(
            MessageType::INFO,
            message,
            NO_CLI,
            "Configure CLI path",
            CLI_PATH,
        );
    }

    fn is_in_folders(&self, path: &Path) -> bool {
        let mut folders = self.workspace.folders().iter();
        folders.any(|folder| path.starts_with(folder))
    }

    /// Offers to sync again once a `PklProject` file was changed.
    pub(super) fn saved(&mut self, place: &Place) {
        let Place::Disk(path) = place else {
            return;
        };
        let directory = path
            .parent()
            .filter(|_| path.file_name().is_some_and(|name| name == PROJECT_FILE));
        let (Some(directory), Some(file)) = (directory, self.workspace.known(place)) else {
            return;
        };
        // One that never was synced was offered to be when it was opened.
        let is_declined = self.workspace.project(directory).is_none()
            && (self.sync.offered.contains(directory) || !self.is_in_folders(directory));
        if !is_declined
            && !self.is_synced(directory, file.text())
            && self.workspace.settings().cli.is_some()
        {
            self.outbox
                .offer("A PklProject file was modified.", OFFER, Question::Sync);
        }
    }

    /// The command and the cache that Pkl is run with.
    fn cli(&mut self) -> Option<(Cli, PathBuf)> {
        let cli = self.workspace.settings().cli.as_deref().map(Cli::new);
        if cli.is_none() {
            self.sync.is_cli_missing = false;
            self.miss_cli();
        }
        Some((cli?, self.workspace.cache()?.to_owned()))
    }

    /// Syncs every project, and answers a request once that is done.
    pub(super) fn sync_projects(&mut self, asked_by: Option<RequestId>) {
        self.sync.asked_by.extend(asked_by);
        if self.sync.is_running {
            return;
        }
        let Some((cli, cache)) = self.cli() else {
            return self.answer_sync();
        };
        self.sync.is_running = true;
        let folders = self.workspace.folders().to_vec();
        let excluded = self.workspace.settings().excluded_directories.clone();
        let before = self.workspace.projects().cloned().collect();
        self.jobs.sync(cli, folders, excluded.into(), before, cache);
        if self.abilities.shows_progress {
            let token = NumberOrString::String(PROGRESS.into());
            let params = WorkDoneProgressCreateParams { token };
            self.outbox
                .ask::<WorkDoneProgressCreate>(params, Question::Other);
            self.progress(WorkDoneProgress::Begin(WorkDoneProgressBegin {
                title: "Syncing Pkl projects".into(),
                ..WorkDoneProgressBegin::default()
            }));
        }
    }

    fn progress(&self, progress: WorkDoneProgress) {
        self.outbox.notify::<Progress>(ProgressParams {
            token: NumberOrString::String(PROGRESS.into()),
            value: ProgressParamsValue::WorkDone(progress),
        });
    }

    pub(super) fn finish_sync(&mut self, synced: Synced) {
        self.sync.is_running = false;
        if self.abilities.shows_progress {
            self.progress(WorkDoneProgress::End(WorkDoneProgressEnd::default()));
        }
        if !synced.errors.is_empty() {
            self.sync.offered.clear();
        }
        self.workspace.set_projects(synced.projects);
        self.forget_readers();
        if synced.errors.is_empty() {
            self.outbox
                .show(MessageType::INFO, "Project sync successful");
        }
        for error in synced.errors {
            let message = format!("Failed to sync project.\n{error}");
            self.outbox.show(MessageType::ERROR, message);
        }
        self.answer_sync();
        self.change_everything();
    }

    fn answer_sync(&mut self) {
        for id in std::mem::take(&mut self.sync.asked_by) {
            self.outbox.answer(id, Ok(serde_json::Value::Null));
        }
    }

    pub(super) fn download(&mut self, package: PackageUri, asked_by: RequestId) {
        let Some((cli, cache)) = self.cli() else {
            return self.outbox.answer(asked_by, Ok(serde_json::Value::Null));
        };
        let waiting = self.downloads.entry(package.clone()).or_default();
        waiting.push(asked_by);
        if waiting.len() == 1 {
            self.jobs.download(cli, package, cache);
        }
    }

    pub(super) fn finish_download(&mut self, package: &PackageUri, result: Result<(), CliError>) {
        if let Err(error) = result {
            let message = format!("Failed to download package `{package}`.\n\n{error}");
            self.outbox.show(MessageType::ERROR, message);
        }
        for id in self.downloads.remove(package).unwrap_or_default() {
            self.outbox.answer(id, Ok(serde_json::Value::Null));
        }
        self.change_everything();
    }
}
