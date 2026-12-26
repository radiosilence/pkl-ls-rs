//! Asking Pkl about the projects of a workspace: what they depend on, and how they are evaluated.

mod cli;
mod state;

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

use indexmap::IndexMap;
use serde::Deserialize;
use thiserror::Error;

use crate::workspace::{PROJECT_FILE, Place, Project, ResolvedDependency};

pub use cli::{Cli, CliError, on_path};
pub use state::{load, load_all};

/// The file in which Pkl writes down what dependencies resolved to.
const RESOLVED_FILE: &str = "PklProject.deps.json";

#[derive(Debug, Error)]
pub enum SyncError {
    #[error(transparent)]
    Cli(#[from] CliError),
    #[error("Could not keep what was learnt about the projects in {}: {source}", folder.display())]
    Save { folder: PathBuf, source: io::Error },
}

/// What came of asking Pkl about some projects.
#[derive(Debug, Default)]
pub struct Synced {
    pub projects: Vec<Project>,
    pub errors: Vec<SyncError>,
}

/// Resolves the dependencies of the projects in some directories, downloads them to a cache, and
/// keeps what is learnt of the workspace's folders. Of a project that cannot be evaluated, what
/// was learnt before is kept.
pub fn sync(
    cli: &Cli,
    folders: &[PathBuf],
    directories: &[PathBuf],
    before: Vec<Project>,
    cache: &Path,
) -> Synced {
    let mut synced = Synced::default();
    match evaluate(cli, directories) {
        Ok(projects) => synced.projects = projects,
        Err(error) if directories.len() < 2 => synced.errors.push(error.into()),
        // One that cannot be evaluated does not keep the others from it.
        Err(_) => {
            for directory in directories {
                match evaluate(cli, std::slice::from_ref(directory)) {
                    Ok(projects) => synced.projects.extend(projects),
                    Err(error) => synced.errors.push(error.into()),
                }
            }
        }
    }
    let mut packages: Vec<_> = synced
        .projects
        .iter()
        .flat_map(|project| project.resolved.values())
        .filter_map(|dependency| match dependency {
            ResolvedDependency::Remote { uri, checksums } => {
                let sha256 = checksums.as_ref().map(|it| it.sha256.clone());
                Some(uri.with_sha256(sha256))
            }
            ResolvedDependency::Local { .. } => None,
        })
        .collect();
    packages.sort_by_cached_key(ToString::to_string);
    packages.dedup();
    if !packages.is_empty()
        && let Err(error) = cli.download(&packages, cache)
    {
        synced.errors.push(error.into());
    }
    for project in before {
        let is_known = |known: &Project| known.directory == project.directory;
        if directories.contains(&project.directory) && !synced.projects.iter().any(is_known) {
            synced.projects.push(project);
        }
    }
    for folder in folders {
        if let Err(source) = state::save(folder, &synced.projects) {
            let folder = folder.clone();
            synced.errors.push(SyncError::Save { folder, source });
        }
    }
    synced
}

fn evaluate(cli: &Cli, directories: &[PathBuf]) -> Result<Vec<Project>, CliError> {
    if directories.is_empty() {
        return Ok(Vec::new());
    }
    let files: Vec<_> = directories
        .iter()
        .map(|directory| directory.join(PROJECT_FILE))
        .collect();
    // A file can change while Pkl is at it, and then is not what was evaluated.
    let texts = files.iter().map(|file| {
        let text = fs::read_to_string(file).unwrap_or_default();
        (file.clone(), text)
    });
    let mut texts: HashMap<_, _> = texts.collect();
    cli.resolve(directories)?;
    let described = cli.describe(&files)?;
    Ok(described
        .into_iter()
        .filter_map(|it| {
            let Place::Disk(file) = Place::from_uri(&it.file) else {
                return None;
            };
            let directory = file.parent()?.to_owned();
            Some(Project {
                text: texts.remove(&file).unwrap_or_default(),
                resolved: resolved_dependencies(&directory),
                metadata: it.metadata,
                directory,
            })
        })
        .collect())
}

fn resolved_dependencies(directory: &Path) -> IndexMap<String, ResolvedDependency> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Resolved {
        resolved_dependencies: IndexMap<String, ResolvedDependency>,
    }
    let text = fs::read_to_string(directory.join(RESOLVED_FILE)).unwrap_or_default();
    serde_json::from_str::<Resolved>(&text)
        .map(|it| it.resolved_dependencies)
        .unwrap_or_default()
}
