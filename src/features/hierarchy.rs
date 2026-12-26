//! What builds on what: classes and modules on those they extend, and members on those they
//! override.

use lsp_types::{Location, Position, TypeHierarchyItem};

use super::{Request, name_range, origin::Origin, symbols::symbol_kind};
use crate::{
    syntax::{Kind, Node},
    workspace::File,
};

impl<'a> Request<'a> {
    /// The classes, modules or members in `files` that build on what a caret is on.
    pub fn implementations(&self, position: Position, files: &[&'a File]) -> Vec<Location> {
        let Some(definition) = self.definition_at(position) else {
            return Vec::new();
        };
        let found = match definition.kind() {
            Kind::Class | Kind::Module => self.subclasses(definition, files, false),
            Kind::ClassProperty | Kind::ClassMethod => self.overrides(definition, files),
            _ => Vec::new(),
        };
        found
            .into_iter()
            .filter_map(|definition| {
                let file = self.analysis.file(definition);
                Some(Location::new(
                    self.client.url(file)?,
                    self.range(file, name_range(definition)),
                ))
            })
            .collect()
    }

    /// The one definition of what a caret is on, with the name of an import being its module's.
    pub(super) fn definition_at(&self, position: Position) -> Option<Node<'a>> {
        let subject = self.subject(self.offset(position))?;
        match self.definitions_of(&subject.target)[..] {
            [definition] => Some(definition),
            _ => None,
        }
    }

    /// The classes and modules in `files` that extend one, or only those that do so themselves.
    pub(super) fn subclasses(
        &self,
        ancestor: Node<'a>,
        files: &[&'a File],
        is_direct: bool,
    ) -> Vec<Node<'a>> {
        let mut found = Vec::new();
        for (request, files) in self.by_project(files) {
            let analysis = &request.analysis;
            found.extend(classes_in(&files).filter(|class| {
                let Some(parent) = analysis.parent(*class) else {
                    return false;
                };
                parent == ancestor || (!is_direct && analysis.is_subclass(parent, ancestor))
            }));
        }
        found
    }

    fn overrides(&self, member: Node<'a>, files: &[&'a File]) -> Vec<Node<'a>> {
        let Some((owner, name)) = member.owner().zip(member.name()) else {
            return Vec::new();
        };
        self.subclasses(owner, files, false)
            .into_iter()
            .flat_map(Node::members)
            .filter(|own| own.kind() == member.kind() && own.name() == Some(name))
            .filter(|own| !own.is_local())
            .collect()
    }

    pub fn type_hierarchy(&self, position: Position) -> Option<TypeHierarchyItem> {
        let definition = self
            .definition_at(position)
            .filter(|it| matches!(it.kind(), Kind::Class | Kind::Module))?;
        self.hierarchy_item(definition)
    }

    pub fn supertypes(&self, item: &TypeHierarchyItem) -> Vec<TypeHierarchyItem> {
        let parent = self
            .hierarchy_definition(item)
            .and_then(|it| self.analysis.parent(it));
        parent
            .and_then(|parent| self.hierarchy_item(parent))
            .into_iter()
            .collect()
    }

    pub fn subtypes(&self, item: &TypeHierarchyItem, files: &[&'a File]) -> Vec<TypeHierarchyItem> {
        let Some(definition) = self.hierarchy_definition(item) else {
            return Vec::new();
        };
        self.subclasses(definition, files, true)
            .into_iter()
            .filter_map(|class| self.hierarchy_item(class))
            .collect()
    }

    fn hierarchy_definition(&self, item: &TypeHierarchyItem) -> Option<Node<'a>> {
        Origin::from_value(item.data.as_ref()?)?.find(self.analysis.workspace)
    }

    fn hierarchy_item(&self, definition: Node<'a>) -> Option<TypeHierarchyItem> {
        let file = self.analysis.file(definition);
        let is_module = definition.is(Kind::Module);
        let own_name = definition.name().filter(|_| !is_module);
        Some(TypeHierarchyItem {
            name: own_name.unwrap_or(file.module_name()).to_owned(),
            kind: symbol_kind(definition),
            tags: None,
            detail: own_name.map(|_| file.module_name().to_owned()),
            uri: self.client.url(file)?,
            range: self.range(file, definition.range()),
            selection_range: self.range(file, name_range(definition)),
            data: Origin::of(file, definition).to_value(),
        })
    }
}

/// Every module of `files`, each followed by its classes.
fn classes_in<'a>(files: &[&'a File]) -> impl Iterator<Item = Node<'a>> {
    files.iter().flat_map(|file| {
        let module = file.module();
        let classes = module.children_of(|kind| kind == Kind::Class);
        [module].into_iter().chain(classes)
    })
}
