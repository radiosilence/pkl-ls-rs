//! The external readers that a project declares.

use super::{Checker, Diagnostic, Group, Severity};
use crate::{
    syntax::{Kind, Node},
    workspace::{PROJECT_FILE, Place, ReaderKind},
};

impl<'a> Checker<'_, 'a> {
    /// Reports the readers that do not work. A `PklProject` file that was not synced has none.
    pub(super) fn check_readers(&mut self) {
        let place = &self.analysis.file(self.module).place;
        let workspace = self.analysis.workspace;
        if !matches!(place, Place::Disk(_)) || place.name() != PROJECT_FILE {
            return;
        }
        let Some(project) = workspace.project_of(place) else {
            return;
        };
        for (kind, key, scheme) in self.declared_readers() {
            let Some(reader) = workspace.reader(kind, &scheme, Some(project)) else {
                continue;
            };
            // To know whether it works it has to be started, which is not worth it for a problem
            // that is not reported anyway.
            let mut problem = Diagnostic::new(key, Severity::Warning, "");
            problem.group(Group::ExternalReaderError);
            if problem.is_suppressed() {
                continue;
            }
            if let Some(Err(error)) = workspace.spec(&reader) {
                problem.message.clone_from(error);
                self.found.push(problem);
            }
        }
    }

    /// The keys of the readers in `evaluatorSettings`, and the schemes that they are.
    fn declared_readers(&self) -> Vec<(ReaderKind, Node<'a>, String)> {
        let mut declared = Vec::new();
        let properties = self.module.members();
        let settings = properties.filter(|it| it.name() == Some("evaluatorSettings"));
        for property in settings.flat_map(Node::subtree) {
            let kinds = [ReaderKind::Module, ReaderKind::Resource];
            let kind = kinds
                .into_iter()
                .find(|kind| property.name() == Some(kind.setting()));
            let Some(kind) = kind.filter(|_| property.kind().is_property()) else {
                continue;
            };
            let bodies = property
                .object_bodies()
                .chain(property.value().into_iter().flat_map(Node::object_bodies));
            for entry in bodies.flat_map(Node::children) {
                if entry.is(Kind::ObjectEntry)
                    && let Some(key) = entry.key()
                    && let Some(scheme) = key.string_value().filter(|scheme| !scheme.is_empty())
                {
                    declared.push((kind, key, scheme));
                }
            }
        }
        declared
    }
}
