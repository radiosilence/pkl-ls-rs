//! Projects, as Pkl itself evaluated them when they were last synced.

use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use super::{
    Place, Workspace,
    package::{Checksums, PackageUri},
};

/// The file that makes a directory a project.
pub const PROJECT_FILE: &str = "PklProject";

/// A directory with a `PklProject` file in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub directory: PathBuf,
    /// What its `PklProject` file said when it was evaluated.
    pub text: String,
    pub metadata: ProjectMetadata,
    /// What the dependencies resolved to, from `PklProject.deps.json`.
    pub resolved: IndexMap<String, ResolvedDependency>,
}

/// What a `PklProject` file evaluates to.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMetadata {
    pub package_name: Option<String>,
    pub package_uri: Option<PackageUri>,
    pub declared_dependencies: IndexMap<String, PackageUri>,
    pub evaluator_settings: Option<EvaluatorSettings>,
    /// The same with its paths made absolute, from Pkl 0.32 on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_evaluator_settings: Option<EvaluatorSettings>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EvaluatorSettings {
    pub module_path: Option<Vec<String>>,
    pub external_module_readers: Option<IndexMap<String, ReaderCommand>>,
    pub external_resource_readers: Option<IndexMap<String, ReaderCommand>>,
}

/// How to start an external reader.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReaderCommand {
    pub executable: String,
    pub arguments: Option<Vec<String>>,
    pub working_dir: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ResolvedDependency {
    /// Another project, by the path to its directory.
    Local { uri: PackageUri, path: String },
    Remote {
        uri: PackageUri,
        checksums: Option<Checksums>,
    },
}

/// What a name such as `@foo` stands for.
#[derive(Clone, Debug)]
pub struct Dependency {
    pub uri: PackageUri,
    /// The directory of a project, or `None` for a package that was downloaded.
    directory: Option<PathBuf>,
}

impl Project {
    /// What a version of a package resolved to.
    fn resolved(&self, package: &PackageUri) -> Option<Dependency> {
        let package = package.to_string();
        let (_, resolved) = self.resolved.iter().find(|(key, _)| {
            // A key ends in the major version.
            let rest = package.strip_prefix(key.as_str());
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        })?;
        match resolved {
            ResolvedDependency::Local { uri, path } => {
                let directory = self.directory.join(path);
                directory.exists().then(|| Dependency {
                    uri: uri.clone(),
                    directory: Some(directory),
                })
            }
            ResolvedDependency::Remote { uri, checksums } => Some(Dependency {
                uri: uri.with_sha256(checksums.as_ref().map(|it| it.sha256.clone())),
                directory: None,
            }),
        }
    }

    /// The dependencies that the `PklProject` file declares, by name.
    pub fn dependencies(&self) -> IndexMap<String, Dependency> {
        let declared = self.metadata.declared_dependencies.iter();
        declared
            .filter_map(|(name, uri)| Some((name.clone(), self.resolved(uri)?)))
            .collect()
    }
}

impl Workspace {
    /// The nearest directory around a file that is a project, synced or not.
    pub fn project_directory(&self, place: &Place) -> Option<PathBuf> {
        let path = match place {
            Place::Disk(path) => path,
            Place::External { project, .. } => return Some(project.as_ref()?.to_path_buf()),
            _ => return None,
        };
        path.ancestors()
            .skip(usize::from(!path.is_dir()))
            .find(|directory| directory.join(PROJECT_FILE).is_file())
            .map(Path::to_owned)
    }

    /// The project a module belongs to, if it was synced.
    pub fn project_of(&self, place: &Place) -> Option<&Project> {
        if self.projects.is_empty() {
            return None;
        }
        self.projects.get(&self.project_directory(place)?)
    }

    /// The dependencies a module can name with `@`.
    ///
    /// `project` is the one they are looked at from, whose versions of them win.
    pub fn dependencies(
        &self,
        place: &Place,
        project: Option<&Project>,
    ) -> Option<IndexMap<String, Dependency>> {
        if let Some(package) = self.package_of(place) {
            let dependency = |uri: &PackageUri| {
                project
                    .and_then(|project| project.resolved(uri))
                    .unwrap_or_else(|| Dependency {
                        uri: uri.clone(),
                        directory: None,
                    })
            };
            let declared = package.dependencies.iter();
            return Some(
                declared
                    .map(|(name, it)| (name.clone(), dependency(&it.uri)))
                    .collect(),
            );
        }
        let own = self.project_of(place)?;
        let mut dependencies = own.dependencies();
        if let Some(project) = project.filter(|project| !std::ptr::eq(*project, own)) {
            for dependency in dependencies.values_mut() {
                if let Some(resolved) = project.resolved(&dependency.uri) {
                    *dependency = resolved;
                }
            }
        }
        Some(dependencies)
    }

    /// The directory a dependency's modules are in.
    pub fn dependency_root(&self, dependency: &Dependency) -> Option<Place> {
        match &dependency.directory {
            Some(directory) => Some(Place::disk(directory)),
            None => self.package_root(&dependency.uri),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dependency_resolves_within_its_major_version() {
        let project = Project {
            directory: PathBuf::new(),
            text: String::new(),
            metadata: serde_json::from_value(serde_json::json!({
                "declaredDependencies": { "birds": "package://example.com/birds@12.0.0" },
            }))
            .unwrap(),
            resolved: serde_json::from_value(serde_json::json!({
                "package://example.com/birds@1": {
                    "type": "remote",
                    "uri": "projectpackage://example.com/birds@1.2.0",
                    "checksums": { "sha256": "abc" },
                },
                "package://example.com/birds@12": {
                    "type": "remote",
                    "uri": "projectpackage://example.com/birds@12.0.3",
                    "checksums": { "sha256": "def" },
                },
            }))
            .unwrap(),
        };
        assert_eq!(
            project.dependencies()["birds"].uri.with_checksum(),
            "package://example.com/birds@12.0.3::sha256:def"
        );
    }
}
