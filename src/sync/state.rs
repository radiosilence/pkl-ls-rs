//! What was learnt of a folder's projects, kept in `.pkl-lsp` beside them for the next time.
//!
//! pkl-lsp keeps the same file, so either server can go on from where the other was.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::workspace::{Project, ProjectMetadata, ResolvedDependency};

const DIRECTORY: &str = ".pkl-lsp";
const FILE: &str = "projects.json";

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct State {
    schema_version: u32,
    pkl_projects: Vec<ProjectState>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectState {
    /// The path of the `PklProject` file from the folder.
    project_file: PathBuf,
    #[serde(flatten)]
    metadata: ProjectMetadata,
    resolved_dependencies: Option<IndexMap<String, ResolvedDependency>>,
}

/// The projects that a folder had when they were last synced, but for those that are gone.
pub fn load(folder: &Path) -> Vec<Project> {
    let path = folder.join(DIRECTORY).join(FILE);
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let state: State = match serde_json::from_str(&text) {
        Ok(state) => state,
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "cannot read the state of projects");
            return Vec::new();
        }
    };
    let projects = state.pkl_projects.into_iter().filter_map(|project| {
        let file = folder.join(project.project_file);
        Some(Project {
            directory: file.is_file().then(|| file.parent())??.to_owned(),
            metadata: project.metadata,
            resolved: project.resolved_dependencies.unwrap_or_default(),
        })
    });
    projects.collect()
}

/// Keeps the projects that are in a folder.
pub(super) fn save(folder: &Path, projects: &[Project]) -> io::Result<()> {
    let own = projects.iter().filter_map(|project| {
        let directory = project.directory.strip_prefix(folder).ok()?;
        Some(ProjectState {
            project_file: directory.join(crate::workspace::PROJECT_FILE),
            metadata: project.metadata.clone(),
            resolved_dependencies: Some(project.resolved.clone()),
        })
    });
    let state = State {
        schema_version: 1,
        pkl_projects: own.collect(),
    };
    let directory = folder.join(DIRECTORY);
    if state.pkl_projects.is_empty() && !directory.exists() {
        return Ok(());
    }
    fs::create_dir_all(&directory)?;
    let ignore = directory.join(".gitignore");
    if !ignore.exists() {
        fs::write(ignore, "*\n")?;
    }
    fs::write(directory.join(FILE), serde_json::to_vec_pretty(&state)?)
}
