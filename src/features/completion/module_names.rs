//! What a module can call itself.

use lsp_types::{CompletionItem, CompletionItemKind};

use super::{
    Caret,
    items::{Items, Rank},
};
use crate::{
    analysis::infer_name,
    render,
    syntax::{Kind, unescape_identifier},
    workspace::Place,
};

impl<'a> Items<'_, 'a> {
    /// Adds the rest of the name that a module has by where it is.
    pub fn add_module_name(&mut self, caret: Caret<'a>) {
        let written: Vec<_> = caret
            .token
            .parent()
            .into_iter()
            .flat_map(|name| name.children_of(|kind| kind == Kind::Identifier))
            .collect();
        let Some((last, complete)) = written.split_last().filter(|(it, _)| **it == caret.token)
        else {
            return;
        };
        let typed = &last.text()[..caret.offset - last.start()];
        let Some(name) = self.name_by_place() else {
            return;
        };
        let is_begun = complete.len() < name.len()
            && complete
                .iter()
                .zip(&name)
                .all(|(own, part)| unescape_identifier(own.text()) == part)
            && name[complete.len()].starts_with(typed.trim_start_matches('`'));
        if !is_begun {
            return;
        }
        let rest: Vec<_> = name[complete.len()..]
            .iter()
            .map(|part| render::identifier(part))
            .collect();
        let item = CompletionItem {
            label: rest.join("."),
            kind: Some(CompletionItemKind::MODULE),
            ..CompletionItem::default()
        };
        self.push(Rank::Expected, item);
    }

    /// The name of the project's package and the path from there, or only that of the file.
    fn name_by_place(&self) -> Option<Vec<String>> {
        let place = &self.request.file.place;
        let own = infer_name(place.name())?;
        let project = self.request.analysis.workspace.project_of(place);
        let package = project.and_then(|project| {
            let name = project.metadata.package_name.as_ref()?;
            Some((name, Place::disk(&project.directory)))
        });
        let Some((package, root)) = package else {
            return Some(vec![own]);
        };
        let path = root.path_to(&place.parent()?);
        let directories = path.iter().flat_map(|path| path.split('/'));
        Some(
            package
                .split('.')
                .chain(directories)
                .map(str::to_owned)
                .chain([own])
                .collect(),
        )
    }
}
