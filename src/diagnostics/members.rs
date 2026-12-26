//! Members that define nothing, or say too much.

use super::{Checker, Group, Severity};
use crate::{
    analysis::{Bindings, Type},
    syntax::{Kind, Node},
};

impl<'a> Checker<'_, 'a> {
    pub(super) fn check_members(&mut self) {
        for node in self.module.subtree() {
            match node.kind() {
                kind if kind.is_property() => self.check_property(node),
                Kind::ClassMethod if node.is_abstract() && node.value().is_some() => {
                    let range = node
                        .child_of(Kind::Assign)
                        .map_or(node.range(), |assign| assign.start()..node.end());
                    self.error(node, "Abstract method cannot have a body")
                        .at(range);
                }
                _ => {}
            }
        }
    }

    /// Checks that a value is given to a property that there is.
    fn check_property(&mut self, property: Node<'a>) {
        let analysis = self.analysis;
        let Some(identifier) = property.identifier() else {
            return;
        };
        // Where the parser gave up, the object that a property is in may not be there.
        let is_loose = property.is(Kind::ObjectProperty) && property.parent() == Some(self.module);
        if is_loose || analysis.is_definition(property) {
            return;
        }
        let this = analysis.this_type(property, &Bindings::default());
        let is_object = analysis.is_subtype(&this, &Type::class(analysis.base.object));
        if !is_object || analysis.may_have_more(&this, true) {
            return;
        }
        let name = property.name().unwrap_or_default();
        if analysis.find_member(&this, name, true).is_none() {
            // Another definition may be in a class that extends this one.
            let severity = if analysis.is_closed(&this) {
                Severity::Error
            } else {
                Severity::Warning
            };
            self.report(
                identifier,
                severity,
                format!("Unresolved property `{name}`"),
            )
            .group(Group::UnresolvedElement);
        }
    }
}
