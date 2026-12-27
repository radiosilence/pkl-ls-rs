//! Where things are defined.

use lsp_types::{LocationLink, Position};

use super::{Request, Subject, Target, name_range};
use crate::{
    analysis::{Element, Substitution, Type},
    syntax::{Kind, Node},
    workspace::File,
};

impl<'a> Request<'a> {
    /// Where what a caret is on is defined. The name of an imported module leads to that module.
    pub fn definition(&self, position: Position) -> Vec<LocationLink> {
        self.links_to(position, |target| self.definitions_of(target))
    }

    /// Where a name is introduced, which for that of an imported module is the import, and for a
    /// member that overrides others is the first of them.
    pub fn declaration(&self, position: Position) -> Vec<LocationLink> {
        self.links_to(position, |target| match target {
            Target::Element(Element::Node(node)) => vec![self.analysis.first_definition(*node)],
            _ => self.definitions_of(target),
        })
    }

    /// Where the class of a value is defined.
    pub fn type_definition(&self, position: Position) -> Vec<LocationLink> {
        let subject = self.subject(self.offset(position));
        self.links_to(position, |target| match target {
            Target::Element(Element::Node(node)) if node.kind().is_type_def() => vec![*node],
            Target::Element(Element::Node(node)) => {
                let there = subject
                    .as_ref()
                    .filter(|_| node.declared_type().is_none())
                    .and_then(|subject| self.type_there(*node, subject));
                self.classes_of(&there.unwrap_or_else(|| {
                    self.analysis
                        .definition_type(*node, &Substitution::default())
                }))
            }
            Target::Element(Element::Referenced(referenced)) => {
                self.classes_of(&referenced.ty.argument(1))
            }
            Target::Value(ty) => self.classes_of(ty),
            Target::Modules(_) => self.definitions_of(target),
        })
    }

    pub fn definitions_of(&self, target: &Target<'a>) -> Vec<Node<'a>> {
        match target {
            Target::Element(Element::Node(node)) if node.is(Kind::Import) => {
                self.imported(*node).into_iter().map(File::module).collect()
            }
            Target::Element(Element::Node(node)) => vec![*node],
            Target::Element(Element::Referenced(referenced)) => referenced.properties.clone(),
            Target::Value(ty) => self.classes_of(ty),
            Target::Modules(files) => files.iter().map(|file| file.module()).collect(),
        }
    }

    /// The definitions of what a value can be, other than null.
    fn classes_of(&self, ty: &Type<'a>) -> Vec<Node<'a>> {
        self.analysis.definitions(&self.analysis.non_null(ty))
    }

    fn links_to(
        &self,
        position: Position,
        definitions: impl FnOnce(&Target<'a>) -> Vec<Node<'a>>,
    ) -> Vec<LocationLink> {
        let Some(Subject { range, target, .. }) = self.subject(self.offset(position)) else {
            return Vec::new();
        };
        let origin = self.range(self.file, range);
        definitions(&target)
            .into_iter()
            .filter_map(|definition| {
                let file = self.analysis.file(definition);
                Some(LocationLink {
                    origin_selection_range: Some(origin),
                    target_uri: self.client.url(file)?,
                    target_range: self.range(file, definition.range()),
                    target_selection_range: self.range(file, name_range(definition)),
                })
            })
            .collect()
    }
}
