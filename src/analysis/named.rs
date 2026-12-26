//! What an identifier names, be it where that is defined or where it is used.

use super::{Analysis, Bindings, Element};
use crate::syntax::{Kind, Node, unescape_identifier};

impl<'a> Analysis<'a> {
    /// What an identifier stands for. An import is itself.
    pub fn named(&self, identifier: Node<'a>) -> Option<Element<'a>> {
        let parent = identifier.parent()?;
        let node = match parent.kind() {
            kind if kind.is_access() => return self.access(parent).map(|(element, _)| element),
            kind if kind.is_property() => return self.defined_property(parent),
            Kind::MethodHeader => parent.parent()?,
            Kind::Class
            | Kind::TypeAlias
            | Kind::Parameter
            | Kind::TypeParameter
            | Kind::Import => parent,
            Kind::QualifiedIdentifier => self.named_in_path(identifier, parent)?,
            _ => return None,
        };
        Some(Element::Node(node))
    }

    /// What one of the names in `foo.Bar` stands for.
    fn named_in_path(&self, identifier: Node<'a>, path: Node<'a>) -> Option<Node<'a>> {
        let owner = path.parent()?;
        if owner.is(Kind::ModuleClause) {
            return Some(owner.module());
        }
        if owner.type_qualifier() == Some(identifier) {
            let name = unescape_identifier(identifier.text());
            return self
                .import_named(owner.module(), name)
                .map(|import| import.node);
        }
        if owner.type_qualifier().is_some() {
            return self.type_definition(owner);
        }
        self.type_or_import(owner, owner.name()?)
    }

    /// Where a property was given its type, which is where it is unless it only has a value here.
    fn defined_property(&self, property: Node<'a>) -> Option<Element<'a>> {
        let own = Element::Node(property);
        if self.is_definition(property) {
            return Some(own);
        }
        let this = self.this_type(property, &Bindings::default());
        if this.is_unknown() {
            return None;
        }
        self.find_member(&this, property.name()?, true)
            .or(Some(own))
    }

    /// The first definition of a member that others override, or else the definition itself.
    pub fn first_definition(&self, definition: Node<'a>) -> Node<'a> {
        let is_member = matches!(definition.kind(), Kind::ClassProperty | Kind::ClassMethod);
        let (Some(owner), Some(name)) = (definition.owner(), definition.name()) else {
            return definition;
        };
        if !is_member || definition.is_local() {
            return definition;
        }
        self.with_ancestors(owner)
            .into_iter()
            .rev()
            .find_map(|ancestor| {
                let members = self.members(ancestor);
                let named = if definition.kind().is_property() {
                    &members.properties
                } else {
                    &members.methods
                };
                named.get(name).copied()
            })
            .unwrap_or(definition)
    }
}
