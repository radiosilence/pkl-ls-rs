//! Imports that follow the files they name when those move.

use lsp_types::WorkspaceEdit;

use super::{Client, Request};
use crate::{
    edit::Edit,
    syntax::{FileId, Node},
    workspace::{File, Place, Workspace, split_scheme},
};

/// Where a file, or a directory of them, was and is to be.
pub struct Move {
    pub from: Place,
    pub to: Place,
}

/// What keeps the imports of a workspace's files leading where they do while some are moved.
/// The changes are to the files where they were.
pub fn follow_moves(
    workspace: &Workspace,
    client: &Client,
    files: &[&File],
    moves: &[Move],
) -> Option<WorkspaceEdit> {
    let mut edits: Vec<(FileId, Edit)> = Vec::new();
    for file in files {
        for owner in file
            .module()
            .subtree()
            .filter(|node| node.kind().has_module_uri())
        {
            let edit = owner
                .module_uri()
                .filter(|_| !owner.is_glob())
                .and_then(|string| follow(workspace, file, string, moves));
            edits.extend(edit.map(|edit| (file.id(), edit)));
        }
    }
    let any = Request::new(workspace, files.first()?, client);
    let edits = edits
        .into_iter()
        .map(|(id, edit)| (workspace.file(id), edit));
    Some(any.workspace_edit(edits))
}

/// Changes the path in a string if it does not lead to the same module any more.
fn follow(workspace: &Workspace, file: &File, string: Node<'_>, moves: &[Move]) -> Option<Edit> {
    let uri = string.string_value()?;
    // Only a path depends on where the module it is in is.
    if split_scheme(&uri).is_some() || uri.starts_with(['@', '/']) || uri.starts_with("...") {
        return None;
    }
    let target = workspace.locate(&uri, file, None)?;
    let (new_place, new_target) = (moved(&file.place, moves), moved(&target, moves));
    if new_place.is_none() && new_target.is_none() {
        return None;
    }
    let from = new_place.as_ref().unwrap_or(&file.place);
    let mut path = workspace.relative_uri(from, new_target.as_ref().unwrap_or(&target))?;
    if uri.starts_with("./") && !path.starts_with('.') {
        path.insert_str(0, "./");
    }
    (path != uri).then(|| Edit::replace(string.string_contents(), path))
}

/// Where a file is to be, if it is moved.
fn moved(place: &Place, moves: &[Move]) -> Option<Place> {
    moves.iter().find_map(|Move { from, to }| {
        let (Place::Disk(place), Place::Disk(from)) = (place, from) else {
            return None;
        };
        let rest = place.strip_prefix(from).ok()?;
        if rest.as_os_str().is_empty() {
            return Some(to.clone());
        }
        to.join(rest.to_str()?)
    })
}
