//! Keeping up with external readers.

use lsp_types::MessageType;

use super::{Server, configuration::READERS};
use crate::workspace::{Delivery, Reader, ReaderKind};

impl Server {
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

    /// Says if something is wrong with a reader in the settings.
    pub(super) fn check_reader(&self, delivery: &Delivery) {
        if let Delivery::Reader(reader, Err(error)) = delivery
            && reader.project.is_none()
        {
            let scheme = &reader.scheme;
            if !self.workspace.is_declared(reader) {
                tracing::warn!(%scheme, "a reader that is installed does not work: {error}");
                return;
            }
            let message =
                format!("Invalid external module reader for scheme \"{scheme}\". {error}.");
            let button = "Configure external readers";
            self.offer_setting(MessageType::WARNING, &message, &message, button, READERS);
        }
    }
}
