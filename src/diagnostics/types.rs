//! Annotations, and types as they are written.

use super::Checker;
use crate::{
    analysis::is_generator_body,
    syntax::{Kind, Node},
};

impl<'a> Checker<'_, 'a> {
    /// Checks that what follows an `@` can be one.
    pub(super) fn check_annotations(&mut self) {
        let is_annotation = |node: &Node<'_>| node.is(Kind::Annotation);
        for annotation in self.module.subtree().filter(is_annotation) {
            // What it names not being found is reported with every other such type.
            let Some(ty) = annotation.type_child() else {
                continue;
            };
            let Some(definition) = self.analysis.type_definition(ty) else {
                continue;
            };
            if !definition.is(Kind::Class)
                || !(self
                    .analysis
                    .is_subclass(definition, self.analysis.base.annotation)
                    || self.analysis.inherits_unknown(definition))
            {
                self.error(ty, "Type is not an annotation");
            } else if definition.is_abstract() {
                self.error(ty, "Type is abstract and cannot be instantiated");
            }
        }
    }

    /// Checks that every type that is named exists.
    pub(super) fn check_type_names(&mut self) {
        let is_declared = |node: &Node<'_>| node.is(Kind::DeclaredType);
        for ty in self.module.subtree().filter(is_declared) {
            let missing = match ty.type_qualifier() {
                Some(module) if !self.analysis.is_imported(module) => Some(module),
                _ if !self.analysis.may_name_type(ty) => ty.identifier(),
                _ => None,
            };
            if let Some(name) = missing {
                self.error(name, format!("Unresolved reference `{}`", name.text()));
            }
        }
    }

    /// Checks how many arguments types are given, and where `module` and `this` are types.
    pub(super) fn check_types(&mut self) {
        for node in self.module.subtree() {
            match node.kind() {
                Kind::DeclaredType => self.check_type_arguments(node),
                Kind::ModuleType => {
                    if let Some(place) = outside_of_module(node) {
                        self.warning(
                            node,
                            format!(
                                "Cannot reference `module` type {place}. This will be an error in \
                                 a future release."
                            ),
                        );
                    }
                }
                Kind::ThisType => {
                    if let Some(place) = outside_of_this(node) {
                        self.error(node, format!("Cannot reference `this` type {place}"));
                    }
                }
                _ => {}
            }
        }
    }

    fn check_type_arguments(&mut self, written: Node<'a>) {
        let given = written.type_arguments().count();
        let taken = self.analysis.written_type(Some(written)).arguments().len();
        if given > 0 && taken > 0 && given != taken {
            self.error(
                written,
                format!("Incorrect type argument count.\nRequired: 0 or {taken}\nActual: {given}"),
            );
        }
    }
}

/// `from const property `foo`` for a property or method that is `const`.
fn from_const(node: Node<'_>) -> Option<String> {
    let kind = if node.kind().is_property() {
        "property"
    } else if node.kind().is_method() {
        "method"
    } else {
        return None;
    };
    let name = node.name().unwrap_or_default();
    node.is_const()
        .then(|| format!("from const {kind} `{name}`"))
}

/// Where a `module` type is, if that is a place that does not belong to a module.
fn outside_of_module(ty: Node<'_>) -> Option<String> {
    let mut found = None;
    for node in ty.ancestors() {
        match node.kind() {
            Kind::ClassExtends => break,
            Kind::Class => return Some("within a class body".into()),
            Kind::TypeAlias => return Some("within a typealias body".into()),
            Kind::Annotation => return Some("within an annotation body".into()),
            // A class around it says more.
            _ => found = from_const(node).or(found),
        }
    }
    found
}

/// Where a `this` type is, if that is a place where `this` is not `const` but has to be.
fn outside_of_this(ty: Node<'_>) -> Option<String> {
    let mut found = None;
    let mut skips_body = false;
    let mut inner = ty;
    for node in ty.ancestors() {
        match node.kind() {
            Kind::ForGenerator | Kind::WhenGenerator => skips_body = true,
            Kind::ObjectEntry if node.key() == Some(inner) => skips_body = true,
            Kind::ObjectBody if skips_body => skips_body = is_generator_body(node),
            Kind::ObjectBody => break,
            // These have a `this` of their own.
            Kind::ConstrainedType if inner.is_expr() => break,
            Kind::MemberPredicate if node.key() == Some(inner) => break,
            Kind::TypeAlias => return Some("from a typealias body".into()),
            // An object around it may still allow it.
            _ => found = from_const(node).or(found),
        }
        inner = node;
    }
    found
}
