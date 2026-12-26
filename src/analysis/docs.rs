//! What the links in doc comments name.

use super::{Analysis, Lookup, scope::first};
use crate::syntax::{Kind, Node, unescape_identifier};

/// A name without its backticks, and whether it is one of a property and not of a method.
fn parse(name: &str) -> (&str, bool) {
    match name.strip_suffix("()") {
        Some(method) => (unescape_identifier(method), false),
        None => (unescape_identifier(name), true),
    }
}

impl<'a> Analysis<'a> {
    /// What `Foo.bar()` names in the documentation of some declaration.
    pub fn doc_target(&self, path: &str, documented: Node<'a>) -> Option<Node<'a>> {
        let mut names = path.split('.');
        let first = self.doc_name(names.next()?, documented)?;
        let first = if first.is(Kind::Import) {
            self.import_target(first)?
        } else {
            first
        };
        names.try_fold(first, |owner, name| {
            if !matches!(owner.kind(), Kind::Class | Kind::Module) {
                return None;
            }
            let (name, is_property) = parse(name);
            let members = self.members(owner);
            let named = if is_property {
                &members.types_and_properties
            } else {
                &members.methods
            };
            named.get(name).copied()
        })
    }

    /// What the first name in a link stands for. An import is itself.
    pub fn doc_name(&self, name: &str, documented: Node<'a>) -> Option<Node<'a>> {
        match name {
            "module" => return Some(documented.module()),
            "this" => {
                return documented
                    .upward()
                    .find(|node| matches!(node.kind(), Kind::Class | Kind::Module));
            }
            _ => {}
        }
        let (name, is_property) = parse(name);
        let lookup = Lookup::named(name, is_property);
        let found = first(|visit| self.each_in_scope(documented, None, &lookup, visit));
        // A module does not inherit the types of the one it extends as names in expressions.
        found.and_then(|(element, _)| element.node()).or_else(|| {
            is_property
                .then(|| self.type_or_import(documented, name))
                .flatten()
        })
    }
}
