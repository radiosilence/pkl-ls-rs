//! Keeping up with external readers.

use std::path::Path;

use indexmap::IndexMap;
use lsp_types::MessageType;

use super::{Server, configuration::READERS};
use crate::{
    readers,
    workspace::{Delivery, Place, Reader, ReaderCommand, ReaderKind, Settings},
};

impl Server {
    /// The readers of installed programs, but for those that what is open in the editor brought.
    pub(super) fn installed_readers(&self) -> IndexMap<String, ReaderCommand> {
        let documents = self.open.keys().filter_map(|place| match place {
            Place::Disk(path) => path.parent().map(Path::to_owned),
            _ => None,
        });
        let folders = self.workspace.folders().iter().cloned();
        readers::installed(&folders.chain(documents).collect::<Vec<_>>())
    }

    /// Looks for the readers of installed programs again if a document outside of the folders was
    /// opened or closed.
    pub(super) fn find_readers_for(&mut self, place: &Place) {
        let folders = self.workspace.folders();
        if let Place::Disk(path) = place
            && !folders.iter().any(|folder| path.starts_with(folder))
        {
            self.find_readers();
        }
    }

    /// Looks for the readers of installed programs again.
    pub(super) fn find_readers(&mut self) {
        let known_readers = self.installed_readers();
        let settings = self.workspace.settings();
        if known_readers != settings.known_readers {
            let settings = Settings {
                known_readers,
                ..settings.clone()
            };
            self.workspace.set_settings(settings);
            self.forget_readers();
            self.change_everything();
        }
    }

    /// Starts anew with external readers, because which there are may have changed.
    pub(super) fn forget_readers(&mut self) {
        self.workspace.forget_readers();
        self.jobs.stop_readers();
    }

    /// Finds out whether the readers in the settings work. Those of a project are looked at
    /// along with its `PklProject` file, and one that nobody declared once something needs it.
    pub(super) fn check_readers(&self) {
        for scheme in self.workspace.settings().readers.keys() {
            self.workspace.spec(&Reader {
                kind: ReaderKind::Module,
                scheme: scheme.as_str().into(),
                project: None,
            });
        }
    }

    /// Says if something is wrong with a reader that no project declares.
    pub(super) fn check_reader(&self, delivery: &Delivery) {
        if let Delivery::Module(place, None) = delivery
            && let Some(reader) = place.reader()
        {
            // It may be that it can read nothing at all.
            self.workspace.spec(&reader);
        }
        if let Delivery::Reader(reader, Err(error)) = delivery
            && reader.project.is_none()
        {
            let scheme = &reader.scheme;
            if !self.workspace.is_declared(reader) {
                let message = format!(
                    "The installed {scheme} cannot read modules for Pkl, which takes a newer \
                     version. {error}."
                );
                return self.outbox.show(MessageType::WARNING, message);
            }
            let message =
                format!("Invalid external module reader for scheme \"{scheme}\". {error}.");
            let button = "Configure external readers";
            self.offer_setting(MessageType::WARNING, &message, &message, button, READERS);
        }
    }
}
