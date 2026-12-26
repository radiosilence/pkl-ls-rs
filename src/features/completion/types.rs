//! Classes and other types that can be named.

use std::ops::ControlFlow;

use super::items::{Items, Rank};
use crate::{
    analysis::{Bindings, Element, TypeKind},
    syntax::{Kind, Node},
};

/// What a type is written for.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    Annotation,
    Superclass,
    New,
    Other,
}

impl<'a> Items<'_, 'a> {
    /// Adds the types that a name in a type, which may come after that of a module, can be of.
    pub fn add_types(&mut self, written: Node<'a>) {
        let analysis = &self.request.analysis;
        let parent = written.parent();
        let used_for = match parent.map(Node::kind) {
            Some(Kind::Annotation) => Use::Annotation,
            Some(Kind::ClassExtends) => Use::Superclass,
            Some(Kind::NewExpr) => Use::New,
            _ => Use::Other,
        };
        let expected = parent.filter(|_| used_for == Use::New).and_then(|new| {
            let expected = analysis.expected_type(new, &Bindings::default());
            match analysis.to_class(&analysis.non_null(&expected))?.kind {
                TypeKind::Class(class, _) | TypeKind::Module(class, _) => Some(class),
                _ => None,
            }
        });
        let mut offer = |name: &str, definition: Node<'a>| {
            if self.is_of_use(definition, used_for) {
                let rank = if Some(definition) == expected {
                    Rank::Expected
                } else if analysis.is_in_base(definition) {
                    Rank::Base
                } else {
                    Rank::Near
                };
                let element = Element::Node(definition);
                self.add_element(rank, name, &element, &Bindings::default());
            }
            ControlFlow::Continue(())
        };
        if let Some(qualifier) = written.type_qualifier() {
            if let Some(module) = analysis.type_module(qualifier) {
                for (name, definition) in &analysis.members(module).types {
                    let _ = offer(name, *definition);
                }
            }
            return;
        }
        let _ = analysis.each_type(written, None, &mut offer);
        if used_for == Use::Other {
            self.add_type_keywords();
        }
    }

    fn is_of_use(&self, definition: Node<'a>, used_for: Use) -> bool {
        let analysis = &self.request.analysis;
        // There can be something of use in a module.
        if definition.is(Kind::Import) {
            return true;
        }
        match used_for {
            Use::Annotation => {
                definition.is(Kind::Class)
                    && !definition.is_abstract()
                    && analysis.is_subclass(definition, analysis.base.annotation)
            }
            Use::Superclass => definition.is(Kind::Class) && definition.is_abstract_or_open(),
            Use::New => {
                definition.is(Kind::TypeAlias)
                    || (definition.is(Kind::Class)
                        && !definition.is_abstract()
                        && !definition.is_external())
            }
            Use::Other => true,
        }
    }
}
