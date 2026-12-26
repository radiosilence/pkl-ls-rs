//! External readers, as projects and settings declare them.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use indexmap::{IndexMap, IndexSet};
use percent_encoding::utf8_percent_encode;
use serde::Deserialize;

use super::{
    File, Place, Project, ReaderCommand, Uri, Want, Workspace,
    place::{PATH, normal_path},
    project::EvaluatorSettings,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReaderKind {
    /// It serves what is imported.
    Module,
    /// It serves what is `read`.
    Resource,
}

impl ReaderKind {
    /// The setting that declares readers of this kind.
    pub fn setting(self) -> &'static str {
        match self {
            Self::Module => "externalModuleReaders",
            Self::Resource => "externalResourceReaders",
        }
    }

    fn declared(self, settings: &EvaluatorSettings) -> Option<&IndexMap<String, ReaderCommand>> {
        match self {
            Self::Module => settings.external_module_readers.as_ref(),
            Self::Resource => settings.external_resource_readers.as_ref(),
        }
    }
}

/// A reader by what it is to serve and who says so.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Reader {
    pub kind: ReaderKind,
    pub scheme: Box<str>,
    /// The directory of the project that declares it, or `None` if none does.
    pub project: Option<Arc<Path>>,
}

impl Place {
    /// The reader that has this, if one does.
    pub fn reader(&self) -> Option<Reader> {
        let Self::External { uri, project } = self else {
            return None;
        };
        Some(Reader {
            kind: ReaderKind::Module,
            scheme: uri.scheme.clone(),
            project: project.clone(),
        })
    }
}

impl Reader {
    fn place(&self, authority: Option<Box<str>>, path: &str) -> Place {
        Place::External {
            uri: Uri {
                scheme: self.scheme.clone(),
                authority,
                path: path.into(),
                query: None,
                fragment: None,
            },
            project: self.project.clone(),
        }
    }

    /// The directory that all others are in, for a reader whose URIs have any.
    pub fn root(&self, authority: &str) -> Place {
        let authority = Some(authority).filter(|authority| !authority.is_empty());
        self.place(authority.map(Into::into), "/")
    }

    /// What stands for every module, for a reader whose URIs have no directories.
    pub fn everything(&self) -> Place {
        self.place(None, "dummy")
    }
}

/// What a reader can do for a scheme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Spec {
    /// Whether its URIs have directories. Otherwise each names a module as `pkl:base` does.
    pub has_hierarchical_uris: bool,
    pub is_globbable: bool,
}

/// Something in a directory that a reader has.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Element {
    pub name: String,
    pub is_directory: bool,
}

impl Element {
    pub(super) fn place_in(&self, directory: &Place) -> Option<Place> {
        let Place::External { uri, project } = directory else {
            return None;
        };
        let name = utf8_percent_encode(&self.name, PATH);
        let path = match (uri.is_opaque(), self.is_directory) {
            (true, true) => return None,
            (true, false) => name.to_string(),
            (false, false) => format!("{}{name}", uri.path),
            (false, true) => format!("{}{name}/", uri.path),
        };
        Some(Place::External {
            uri: Uri {
                path: path.into(),
                ..uri.clone()
            },
            project: project.clone(),
        })
    }
}

impl Workspace {
    /// The reader for a scheme, as seen from a project, whose own readers come first.
    pub fn reader(
        &self,
        kind: ReaderKind,
        scheme: &str,
        project: Option<&Project>,
    ) -> Option<Reader> {
        let settings = project.and_then(|it| it.metadata.evaluator_settings.as_ref());
        let declared = settings.and_then(|settings| kind.declared(settings));
        let project = if declared.is_some_and(|readers| readers.contains_key(scheme)) {
            Some(project?.directory.as_path().into())
        } else if kind == ReaderKind::Module && self.settings.reader(scheme).is_some() {
            None
        } else {
            return None;
        };
        Some(Reader {
            kind,
            scheme: scheme.into(),
            project,
        })
    }

    /// The reader of modules for a scheme that a module can import from.
    pub fn reader_from(
        &self,
        scheme: &str,
        from: &File,
        project: Option<&Project>,
    ) -> Option<Reader> {
        let project = self.project_of(&from.place).or(project);
        self.reader(ReaderKind::Module, scheme, project)
    }

    /// Every reader of modules that a module can import from.
    pub fn readers_from(&self, from: &File, project: Option<&Project>) -> Vec<Reader> {
        let project = self.project_of(&from.place).or(project);
        let settings = project.and_then(|it| it.metadata.evaluator_settings.as_ref());
        let declared = settings.and_then(|settings| ReaderKind::Module.declared(settings));
        let schemes: IndexSet<_> = declared
            .into_iter()
            .chain([&self.settings.readers, &self.settings.known_readers])
            .flat_map(IndexMap::keys)
            .collect();
        schemes
            .into_iter()
            .filter_map(|scheme| self.reader(ReaderKind::Module, scheme, project))
            .collect()
    }

    /// Whether a project or the settings say that there is this reader, and it is not one that is
    /// known by itself.
    pub fn is_declared(&self, reader: &Reader) -> bool {
        reader.project.is_some() || self.settings.readers.contains_key(&*reader.scheme)
    }

    /// What was heard of a reader so far.
    pub fn heard_spec(&self, reader: &Reader) -> Option<&Result<Spec, String>> {
        self.specs.get(reader)
    }

    /// What a reader can do or what is wrong with it, or `None` if that is yet to be heard.
    pub fn spec(&self, reader: &Reader) -> Option<&Result<Spec, String>> {
        let spec = self.heard_spec(reader);
        if spec.is_none() {
            self.want(Want::Reader(reader.clone()));
        }
        spec
    }

    /// How to start the reader that has something, or `None` if none does.
    pub fn command_for(&self, want: &Want) -> Option<ReaderCommand> {
        match want {
            Want::Reader(reader) => self.reader_command(reader),
            Want::Module(place) | Want::Listing(place) => self.reader_command(&place.reader()?),
        }
    }

    /// How to start a reader.
    pub fn reader_command(&self, reader: &Reader) -> Option<ReaderCommand> {
        let Some(project) = &reader.project else {
            let declared = self.settings.reader(&reader.scheme)?;
            return Some(in_directories(declared, &self.folders));
        };
        let metadata = &self.projects.get(&**project)?.metadata;
        let command = |settings: &Option<EvaluatorSettings>| {
            let readers = reader.kind.declared(settings.as_ref()?)?;
            readers.get(&*reader.scheme).cloned()
        };
        // Pkl made the paths of these absolute itself.
        command(&metadata.resolved_evaluator_settings).or_else(|| {
            let declared = command(&metadata.evaluator_settings)?;
            Some(in_directories(&declared, &[project.to_path_buf()]))
        })
    }
}

/// Has relative paths begin at the first directory in which there is something at them. The
/// name of a command is no path.
fn in_directories(command: &ReaderCommand, directories: &[PathBuf]) -> ReaderCommand {
    let resolve = |path: &str| {
        let paths: Vec<_> = directories.iter().map(|it| it.join(path)).collect();
        let found = paths.iter().find(|path| path.exists()).or(paths.first());
        found.map_or(path.to_owned(), |path| {
            normal_path(path).to_string_lossy().into_owned()
        })
    };
    let executable = &command.executable;
    ReaderCommand {
        executable: if executable.contains(['/', '\\']) {
            resolve(executable)
        } else {
            executable.clone()
        },
        arguments: command.arguments.clone(),
        working_dir: command.working_dir.as_deref().map(resolve),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paths_begin_at_a_directory() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("reader"), "").unwrap();
        let elsewhere = folder.path().join("elsewhere");
        let command = |executable: &str| {
            let command = ReaderCommand {
                executable: executable.into(),
                arguments: None,
                working_dir: Some(".".into()),
            };
            in_directories(&command, &[elsewhere.clone(), folder.path().into()])
        };
        let path = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
        assert_eq!(command("./reader").executable, path("reader"));
        assert_eq!(command("reader").executable, "reader");
        assert_eq!(command("/bin/reader").executable, "/bin/reader");
        assert_eq!(
            command("reader").working_dir,
            Some(folder.path().to_string_lossy().into_owned())
        );
    }
}
