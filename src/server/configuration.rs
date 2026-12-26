//! What a user sets in the editor.

use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use lsp_types::{ConfigurationItem, ConfigurationParams, request::WorkspaceConfiguration};
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{Server, outbox::Question};
use crate::{format::GrammarVersion, sync::Cli, workspace::Settings};

const CLI_PATH: &str = "pkl.cli.path";
const GRAMMAR_VERSION: &str = "pkl.formatter.grammarVersion";
const MODULEPATH: &str = "pkl.modulepath";
const EXCLUDED: &str = "pkl.projects.excludedDirectories";
const READERS: &str = "pkl.externalModuleReaders";

const SECTIONS: [&str; 5] = [CLI_PATH, GRAMMAR_VERSION, MODULEPATH, EXCLUDED, READERS];

impl Server {
    /// Asks the editor for the settings, if it can be asked.
    pub(super) fn ask_for_settings(&mut self) {
        if !self.abilities.has_configuration {
            return;
        }
        let items = SECTIONS.map(|section| ConfigurationItem {
            scope_uri: None,
            section: Some(section.into()),
        });
        let params = ConfigurationParams {
            items: items.into(),
        };
        self.outbox
            .ask::<WorkspaceConfiguration>(params, Question::Settings);
    }

    /// Takes the settings as the editor answered, in the order they were asked for.
    pub(super) fn take_settings(&mut self, values: &Value) {
        let value = |section: &str| {
            let index = SECTIONS.iter().position(|own| *own == section)?;
            values.get(index).cloned()
        };
        self.set_settings(value);
    }

    /// Takes the settings from an object that has them all, with one for each part of a name.
    pub(super) fn take_all_settings(&mut self, all: &Value) {
        self.set_settings(|section| {
            all.pointer(&format!("/{}", section.replace('.', "/")))
                .cloned()
        });
    }

    fn set_settings(&mut self, value: impl Fn(&str) -> Option<Value>) {
        let folders = self.workspace.folders();
        let settings = Settings {
            cli: read::<PathBuf>(CLI_PATH, &value)
                .filter(|path| !path.as_os_str().is_empty())
                .or_else(Cli::on_path),
            grammar_version: match read::<String>(GRAMMAR_VERSION, &value).as_deref() {
                Some("1") => GrammarVersion::V1,
                Some("2") | None => GrammarVersion::V2,
                Some(other) => {
                    tracing::warn!("{GRAMMAR_VERSION} cannot be {other:?}");
                    GrammarVersion::V2
                }
            },
            modulepath: read::<Vec<PathBuf>>(MODULEPATH, &value)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|path| in_folders(folders, path))
                .collect(),
            excluded_directories: read(EXCLUDED, &value).unwrap_or_default(),
            readers: read::<IndexMap<_, _>>(READERS, &value).unwrap_or_default(),
        };
        tracing::debug!(?settings, "took the settings");
        self.has_settings = true;
        if settings != *self.workspace.settings() {
            self.workspace.set_settings(settings);
            self.found = None;
            self.change_everything();
        }
        self.offer_sync();
        self.answer_waiting();
    }
}

/// A setting, or `None` if it is not set or not what it should be.
fn read<T: DeserializeOwned>(section: &str, value: impl Fn(&str) -> Option<Value>) -> Option<T> {
    let value = value(section).filter(|value| !value.is_null())?;
    serde_json::from_value(value)
        .inspect_err(|error| tracing::warn!("{section} cannot be read: {error}"))
        .ok()
}

/// A path as it is if it is absolute, or else in the first folder that has it.
fn in_folders(folders: &[PathBuf], path: PathBuf) -> Option<PathBuf> {
    if path.is_absolute() {
        return Some(path);
    }
    let mut paths = folders.iter().map(|folder: &PathBuf| folder.join(&path));
    paths.find(|path: &PathBuf| Path::exists(path))
}
