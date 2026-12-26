//! What a user sets in the editor.

use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use lsp_types::{
    Command, ConfigurationItem, ConfigurationParams, MessageType, notification::Notification,
    request::WorkspaceConfiguration,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use super::{Server, outbox::Question};
use crate::{
    format::GrammarVersion,
    sync::on_path,
    workspace::{ReaderCommand, Settings},
};

pub(super) const CLI_PATH: &str = "pkl.cli.path";
const GRAMMAR_VERSION: &str = "pkl.formatter.grammarVersion";
const MODULEPATH: &str = "pkl.modulepath";
const EXCLUDED: &str = "pkl.projects.excludedDirectories";
pub(super) const READERS: &str = "pkl.externalModuleReaders";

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
        self.set_settings(|section| in_object(all, section));
    }

    fn set_settings(&mut self, value: impl Fn(&str) -> Option<Value>) {
        // An editor may ask its extension for a server's settings, and one that was not written
        // for this server has none. What came with `initialize` still says what a user wants.
        let value = |section: &str| {
            value(section)
                .filter(|value| !value.is_null())
                .or_else(|| in_object(&self.defaults, section))
        };
        let folders = self.workspace.folders();
        let settings = Settings {
            cli: read::<PathBuf>(CLI_PATH, &value)
                .filter(|path| !path.as_os_str().is_empty())
                .or_else(|| on_path("pkl")),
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
            readers: read(READERS, &value).unwrap_or_default(),
            known_readers: known_readers(),
        };
        tracing::debug!(?settings, "took the settings");
        self.has_settings = true;
        if settings != *self.workspace.settings() {
            let has_other_readers = settings.readers != self.workspace.settings().readers;
            self.workspace.set_settings(settings);
            if has_other_readers {
                self.forget_readers();
                self.check_readers();
            }
            self.found = None;
            self.change_everything();
        }
        self.offer_sync();
        self.answer_waiting();
    }
}

/// A setting in an object that has an object for each part of a name but the last.
fn in_object(all: &Value, section: &str) -> Option<Value> {
    all.pointer(&format!("/{}", section.replace('.', "/")))
        .cloned()
}

/// `pkl/actionableNotification`, a message with buttons that run commands in the editor.
enum ActionableNotification {}

#[derive(Deserialize, Serialize)]
struct ActionableParams {
    #[serde(rename = "type")]
    typ: MessageType,
    message: String,
    commands: Vec<Command>,
}

impl Notification for ActionableNotification {
    type Params = ActionableParams;
    const METHOD: &'static str = "pkl/actionableNotification";
}

impl Server {
    /// Shows a message with a button that leads to a setting, or another message to an editor
    /// that cannot open settings.
    pub(super) fn offer_setting(
        &self,
        typ: MessageType,
        message: &str,
        otherwise: &str,
        button: &str,
        setting: &str,
    ) {
        if !self.abilities.opens_settings {
            return self.outbox.show(typ, otherwise);
        }
        self.outbox
            .notify::<ActionableNotification>(ActionableParams {
                typ,
                message: message.into(),
                commands: vec![Command {
                    title: button.into(),
                    command: "pkl.configure".into(),
                    arguments: Some(vec![setting.into()]),
                }],
            });
    }
}

/// The readers of programs that are installed and have a scheme of their own.
fn known_readers() -> IndexMap<String, ReaderCommand> {
    // hk, which runs git hooks, passes this to Pkl itself when it evaluates its configuration.
    let hk = on_path("hk").map(|path| ReaderCommand {
        executable: path.to_string_lossy().into_owned(),
        arguments: Some(vec!["read".into()]),
        working_dir: None,
    });
    hk.map(|command| ("hk".into(), command))
        .into_iter()
        .collect()
}

/// A setting, or `None` if it is not set or not what it should be.
fn read<T: DeserializeOwned>(section: &str, value: &impl Fn(&str) -> Option<Value>) -> Option<T> {
    serde_json::from_value(value(section)?)
        .inspect_err(|error| tracing::warn!("{section} cannot be read: {error}"))
        .ok()
}

/// A path as it is if it is absolute, or else in the first folder that has it. If none does it
/// may yet be made in the first.
fn in_folders(folders: &[PathBuf], path: PathBuf) -> Option<PathBuf> {
    if path.is_absolute() {
        return Some(path);
    }
    let mut paths = folders.iter().map(|folder| folder.join(&path));
    let first = paths.clone().next();
    paths.find(|path| Path::exists(path)).or(first)
}
