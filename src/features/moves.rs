//! Imports that follow the files they name when those move.

use lsp_types::WorkspaceEdit;

use super::{
    Client, Request,
    uri_text::{contents_for, encode, escape_pattern},
};
use crate::{
    analysis::infer_name,
    edit::Edit,
    render,
    syntax::{FileId, Kind, Node},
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
        let importer = Importer {
            workspace,
            file,
            place: moved(&file.place, moves),
            moves,
        };
        for owner in file
            .module()
            .subtree()
            .filter(|node| node.kind().has_module_uri())
        {
            let followed = importer.follow(owner).unwrap_or_default();
            edits.extend(followed.into_iter().map(|edit| (file.id(), edit)));
        }
    }
    let any = Request::new(workspace, files.first()?, client);
    let edits = edits
        .into_iter()
        .map(|(id, edit)| (workspace.file(id), edit));
    Some(any.workspace_edit(edits))
}

/// A module that names others.
struct Importer<'a> {
    workspace: &'a Workspace,
    file: &'a File,
    /// Where it is to be, if it is moved.
    place: Option<Place>,
    moves: &'a [Move],
}

impl Importer<'_> {
    /// Changes what an import or the like says if it does not lead to the same modules any more.
    fn follow(&self, owner: Node<'_>) -> Option<Vec<Edit>> {
        let string = owner.module_uri()?;
        let uri = string.string_value()?;
        let new = if owner.is_glob() {
            self.new_pattern(&uri)?
        } else {
            self.new_uri(&uri)?
        };
        if new == uri {
            return None;
        }
        let mut edits = vec![Edit::replace(
            string.string_contents(),
            contents_for(string, &new),
        )];
        // An import that does not say what it is called is called after its URI.
        if owner.is(Kind::Import)
            && owner.identifier().is_none()
            && let Some(name) =
                infer_name(&uri).filter(|name| infer_name(&new).as_ref() != Some(name))
        {
            let alias = format!(" as {}", render::identifier(&name));
            edits.push(Edit::insert(string.end(), alias));
        }
        Some(edits)
    }

    /// Where the module is once everything has moved.
    fn new_place(&self) -> &Place {
        self.place.as_ref().unwrap_or(&self.file.place)
    }

    /// A URI in the form of an old one, if its form allows, for where its module is to be.
    fn new_uri(&self, uri: &str) -> Option<String> {
        let target = self.workspace.locate(uri, self.file, None)?;
        let new_target = moved(&target, self.moves);
        // Only these depend on where the module that they are in is.
        let is_relative = split_scheme(uri).is_none() && !uri.starts_with(['@', '/']);
        if new_target.is_none() && (self.place.is_none() || !is_relative) {
            return None;
        }
        let to = new_target.as_ref().unwrap_or(&target);
        let path_from = |root: &Place| {
            let path = root.path_to(to)?;
            (!path.starts_with("../")).then_some(path)
        };
        let on_modulepath = || {
            let project = self.workspace.project_of(&self.file.place);
            let roots = self.workspace.modulepath(project);
            roots.iter().find_map(path_from)
        };
        let same_form = if let Some((scheme, _)) = split_scheme(uri) {
            match scheme {
                "modulepath" => {
                    on_modulepath().map(|path| format!("modulepath:/{}", encode(&path)))
                }
                "file" => Some(to.uri()),
                _ => return None,
            }
        } else if let Some(rest) = uri.strip_prefix("...") {
            let rest = rest.strip_prefix('/').unwrap_or(self.file.place.name());
            self.path_above(rest, &target, to)
        } else if uri.starts_with('@') {
            let (root, _) = self.workspace.dependency_of(uri, self.file, None)?;
            let name = uri.split('/').next()?;
            path_from(&root).map(|path| format!("{name}/{path}"))
        } else if uri.starts_with('/') {
            if self.workspace.is_on_modulepath(&self.file.place) {
                on_modulepath().map(|path| format!("/{path}"))
            } else {
                path_from(&Place::disk("/".as_ref())).map(|path| format!("/{path}"))
            }
        } else {
            None
        };
        // Without a path from one to the other, it is left as it is. The URI of a file would only
        // be right on this machine.
        same_form.or_else(|| Some(like(uri, self.path_to(to)?)))
    }

    fn path_to(&self, to: &Place) -> Option<String> {
        let from = self.new_place();
        self.workspace.relative_uri(from, to).or_else(|| {
            // From outside of the module path, a path leads to any file.
            let is_plain = !self.workspace.is_on_modulepath(from) && matches!(to, Place::Disk(_));
            is_plain.then(|| from.parent()?.path_to(to)).flatten()
        })
    }

    /// `.../path`, which leads to the first such path from the directories further up.
    ///
    /// `rest` is the path there was, which is kept if it leads there still.
    fn path_above(&self, rest: &str, target: &Place, to: &Place) -> Option<String> {
        let directories_above = |place: &Place| -> Option<Vec<Place>> {
            Some(std::iter::successors(place.parent()?.parent(), Place::parent).collect())
        };
        let found_in = directories_above(&self.file.place)?
            .into_iter()
            .find(|directory| directory.join(rest).as_ref() == Some(target))?;
        let found_in = moved(&found_in, self.moves).unwrap_or(found_in);
        // Further up than it was found is what only this machine has.
        let is_below = |directory: &Place| {
            *directory == found_in
                || found_in
                    .path_to(directory)
                    .is_some_and(|path| !path.starts_with(".."))
        };
        let above = directories_above(self.new_place())?;
        let paths: Vec<_> = above
            .iter()
            .filter(|directory| is_below(directory))
            .filter_map(|directory| directory.path_to(to))
            .filter(|path| !path.starts_with("../"))
            .collect();
        let path = paths.iter().find(|path| *path == rest).or(paths.first())?;
        let first = above
            .iter()
            .filter_map(|directory| directory.join(path))
            .find(|place| place == to || self.workspace.exists(place))?;
        (first == *to).then(|| {
            if path == self.new_place().name() && rest == self.file.place.name() {
                "...".into()
            } else {
                format!(".../{path}")
            }
        })
    }

    /// A relative pattern that begins in the same directory as an old one.
    fn new_pattern(&self, pattern: &str) -> Option<String> {
        if split_scheme(pattern).is_some() || pattern.starts_with(['@', '/']) {
            return None;
        }
        let wild = pattern.find(['*', '?', '[', '{', '\\']);
        let start = pattern[..wild.unwrap_or(pattern.len())]
            .rfind('/')
            .map_or(0, |slash| slash + 1);
        let directory = self.file.place.parent()?.join(&pattern[..start])?;
        let new_directory = moved(&directory, self.moves);
        if new_directory.is_none() && self.place.is_none() {
            return None;
        }
        // There is no path from a directory to itself, so it goes to something in there.
        let inside = new_directory.unwrap_or(directory).join("*")?;
        let path = self.path_to(&inside)?;
        let mut path = escape_pattern(path.strip_suffix('*')?);
        path.push_str(&pattern[start..]);
        Some(like(pattern, path))
    }
}

/// A relative path that begins with a dot if another did.
fn like(old: &str, mut path: String) -> String {
    if old.starts_with("./") && !path.starts_with('.') {
        path.insert_str(0, "./");
    }
    path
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
