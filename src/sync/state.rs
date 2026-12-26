//! What was learnt of a folder's projects, kept for the next time.
//!
//! It is kept in the user's cache and not in the folder. It names programs to run, so a folder
//! that came with its own would be able to run anything as soon as it is opened.

use std::{
    collections::BTreeSet,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::workspace::{
    PROJECT_FILE, Project, ProjectMetadata, ResolvedDependency, cache_directory,
};

/// The version of the format. One that is of another is of no use.
const VERSION: u32 = 1;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct State {
    version: u32,
    /// The folder this is about.
    folder: PathBuf,
    projects: Vec<ProjectState>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectState {
    /// The path of the `PklProject` file from the folder.
    project_file: PathBuf,
    /// What that file said.
    text: String,
    #[serde(flatten)]
    metadata: ProjectMetadata,
    resolved_dependencies: IndexMap<String, ResolvedDependency>,
}

/// Where the state of a folder is kept.
fn path(folder: &Path) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    folder.hash(&mut hasher);
    let name = format!("{:016x}.json", hasher.finish());
    cache_directory(env!("CARGO_PKG_NAME"))
        .join("projects")
        .join(name)
}

/// The projects that a folder had when they were last synced, but for those that are gone.
pub fn load(folder: &Path) -> Vec<Project> {
    let path = path(folder);
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let state = match serde_json::from_str::<State>(&text) {
        Ok(state) if state.version == VERSION && state.folder == folder => state,
        Ok(_) => return Vec::new(),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "cannot read the state of projects");
            return Vec::new();
        }
    };
    let projects = state.projects.into_iter().filter_map(|project| {
        let file = folder.join(project.project_file);
        Some(Project {
            directory: file.is_file().then(|| file.parent())??.to_owned(),
            text: project.text,
            metadata: project.metadata,
            resolved: project.resolved_dependencies,
        })
    });
    projects.collect()
}

/// The projects in some directories and around them, whichever folder they were synced with. What
/// was learnt last comes last.
pub fn load_all(directories: &[PathBuf]) -> Vec<Project> {
    let folders: BTreeSet<_> = directories.iter().flat_map(|it| it.ancestors()).collect();
    let mut folders: Vec<_> = folders
        .into_iter()
        .filter_map(|folder| Some((fs::metadata(path(folder)).ok()?.modified().ok()?, folder)))
        .collect();
    folders.sort();
    let folders = folders.into_iter();
    folders.flat_map(|(_, folder)| load(folder)).collect()
}

/// Keeps the projects that are in a folder.
pub(super) fn save(folder: &Path, projects: &[Project]) -> io::Result<()> {
    let own = projects.iter().filter_map(|project| {
        let directory = project.directory.strip_prefix(folder).ok()?;
        Some(ProjectState {
            project_file: directory.join(PROJECT_FILE),
            text: project.text.clone(),
            metadata: project.metadata.clone(),
            resolved_dependencies: project.resolved.clone(),
        })
    });
    let state = State {
        version: VERSION,
        folder: folder.to_owned(),
        projects: own.collect(),
    };
    let path = path(folder);
    if state.projects.is_empty() && !path.exists() {
        return Ok(());
    }
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    fs::write(path, serde_json::to_vec_pretty(&state)?)
}
