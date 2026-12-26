//! What can only be made from `const` members: a `const` member itself, and whatever is
//! evaluated without an object of its module.

use super::{Checker, access::is_of_this};
use crate::{
    analysis::Scope,
    syntax::{Kind, Node},
    workspace::Version,
};

/// The first version in which type aliases can only use `const` members.
const CONST_IN_ALIASES: Version = Version::new(0, 26);

const HOW_TO_FIX: &str = "To fix, either make the accessed member `const`, or add a self-import of \
                          this module, and access this member off of the self import.";

/// Whether an expression has to be `const`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Constness {
    None,
    /// It is the value of a `const` member.
    Member,
    /// It is in an object that a `const` member makes, whose own members may be used.
    Object,
}

fn constness(node: Node<'_>) -> Constness {
    let around = node.enclosing(|kind| {
        kind == Kind::ClassProperty || kind.is_method() || kind == Kind::ObjectBody
    });
    match around {
        Some(body) if body.is(Kind::ObjectBody) && body.is_const_scope() => Constness::Object,
        Some(member) if !member.is(Kind::ObjectBody) && member.is_const() => Constness::Member,
        _ => Constness::None,
    }
}

/// What is evaluated without an object of its module.
fn is_static(kind: Kind) -> bool {
    kind.is_type_def() || kind == Kind::Annotation
}

/// Whether `this` is a value being tested and not an object, between a node and what `stops`.
fn has_own_this(node: Node<'_>, stops: Kind) -> bool {
    node.enclosing(|kind| {
        matches!(kind, Kind::ConstrainedType | Kind::MemberPredicate) || kind == stops
    })
    .is_some_and(|node| !node.is(stops))
}

impl<'a> Checker<'_, 'a> {
    pub(super) fn check_const_access(&mut self, access: Node<'a>, target: Node<'a>, scope: Scope) {
        // A member of anything but the module or `this` is no part of what surrounds it.
        if access.is(Kind::QualifiedAccess)
            && !access
                .expr()
                .is_some_and(|it| matches!(it.kind(), Kind::ModuleExpr | Kind::ThisExpr))
        {
            return;
        }
        let is_in_const_object = target
            .enclosing(|kind| kind == Kind::ObjectBody)
            .is_some_and(Node::is_const_scope);
        if target.is_const() || is_in_const_object {
            return;
        }
        let constness = constness(access);
        let is_own = is_of_this(access, scope);
        let is_allowed = (is_own && has_own_this(access, Kind::ClassProperty))
            || (constness == Constness::Object && (is_own || access.is(Kind::SuperAccess)));
        let Some(identifier) = access.identifier().filter(|_| !is_allowed) else {
            return;
        };
        let action = if target.kind().is_property() {
            "reference property"
        } else {
            "call method"
        };
        let name = access.name().unwrap_or_default();
        if constness != Constness::None {
            self.error(
                identifier,
                format!("Cannot {action} `{name}` from here because it is not `const`."),
            );
            return;
        }
        let Some(user) = access.enclosing(is_static) else {
            return;
        };
        if target.parent() != Some(self.module) {
            return;
        }
        if user.is(Kind::TypeAlias) && self.analysis.pkl_version(self.module) < CONST_IN_ALIASES {
            self.warning(
                identifier,
                format!(
                    "Should not {action} `{name}` from here because it is not `const`.\n\nIn Pkl \
                     0.26, typealiases can only reference `const` members of their enclosing \
                     module, and this code is considered breaking.\n\n{HOW_TO_FIX}"
                ),
            );
        } else {
            self.error(
                identifier,
                format!(
                    "Cannot {action} `{name}` from here because it is not `const`.\n\nClasses, \
                     typealiases, and annotations can only reference `const` members of their \
                     enclosing module.\n\n{HOW_TO_FIX}"
                ),
            );
        }
    }

    pub(super) fn check_const_module(&mut self, node: Node<'a>) {
        // Of `module.foo`, `foo` is what is checked.
        if is_receiver(node) {
            return;
        }
        let member = node.enclosing(|kind| kind == Kind::ClassProperty || kind.is_method());
        if member.is_some_and(Node::is_const) || node.enclosing(is_static).is_some() {
            self.error(
                node,
                "Cannot reference `module` from here because it is not `const`",
            );
        }
    }

    pub(super) fn check_const_this(&mut self, node: Node<'a>) {
        if !is_receiver(node)
            && !has_own_this(node, Kind::ObjectBody)
            && constness(node) == Constness::Member
        {
            self.error(
                node,
                "Cannot reference `this` from here because it is not `const`",
            );
        }
    }
}

fn is_receiver(node: Node<'_>) -> bool {
    node.parent()
        .is_some_and(|parent| parent.is(Kind::QualifiedAccess) && parent.expr() == Some(node))
}
