//! Names in expressions, and calls.

use super::{Checker, Fix, Group, Severity};
use crate::{
    analysis::{Bindings, Element, Scope, Type},
    edit::Edit,
    render,
    syntax::{Kind, Node},
};

impl<'a> Checker<'_, 'a> {
    pub(super) fn check_accesses(&mut self) {
        for node in self.module.subtree() {
            match node.kind() {
                kind if kind.is_access() => self.check_access(node),
                Kind::ThisExpr => self.check_const_this(node),
                Kind::ModuleExpr => self.check_const_module(node),
                _ => {}
            }
        }
    }

    fn check_access(&mut self, access: Node<'a>) {
        let analysis = self.analysis;
        let Some((element, scope)) = analysis.access(access) else {
            self.check_unresolved(access);
            return;
        };
        let Element::Node(target) = element else {
            return;
        };
        if target.kind().is_property() {
            self.check_const_access(access, target, scope);
            self.check_recursion(access, target);
        } else if target.kind().is_method() {
            self.check_const_access(access, target, scope);
            self.check_argument_count(access, target);
            self.check_type_argument_count(access, target);
        }
        if access.is(Kind::QualifiedAccess) {
            self.check_conversion(access, target);
        }
    }

    fn check_unresolved(&mut self, access: Node<'a>) {
        let analysis = self.analysis;
        let (Some(identifier), Some(name)) = (access.identifier(), access.name()) else {
            return;
        };
        let receiver = analysis.receiver_type(access, &Bindings::default());
        // A dynamic object may have any property, but has no methods of its own.
        let may_have_any = receiver.is(analysis.base.dynamic) && access.is_property_access();
        if receiver.is_unknown() || may_have_any {
            return;
        }
        let severity = if analysis.is_closed(&receiver) {
            Severity::Error
        } else {
            Severity::Warning
        };
        // `a < b > (c)` is a call of `a`, with `b` as its type argument.
        let is_comparison =
            access.type_argument_list().is_some() && analysis.find_access(access, true).is_some();
        if is_comparison {
            let start = match access.kind() {
                Kind::UnqualifiedAccess => identifier.start(),
                _ => access.start(),
            };
            let edits = vec![
                Edit::insert(start, "("),
                Edit::insert(identifier.end(), ")"),
            ];
            let message = format!(
                "Cannot call `{name}` because it is not a method. If you meant to write a \
                 comparison instead, wrap the left-hand side in parentheses."
            );
            self.report(access, severity, message)
                .at(start..identifier.end())
                .group(Group::UnresolvedElement)
                .fix(Fix::edit(
                    "Wrap left-hand side with parentheses",
                    access,
                    edits,
                ));
            return;
        }
        self.report(access, severity, format!("Unresolved reference `{name}`"))
            .at(identifier.range())
            .group(Group::UnresolvedElement);
    }

    /// Checks that a property is not made from itself.
    fn check_recursion(&mut self, access: Node<'a>, target: Node<'a>) {
        let is_of_this = match access.kind() {
            Kind::UnqualifiedAccess => true,
            Kind::QualifiedAccess => access.expr().is_some_and(|it| it.is(Kind::ThisExpr)),
            _ => false,
        };
        let evaluated_with = access.enclosing(|kind| {
            kind.is_object_member() || kind.is_module_member() || kind == Kind::FunctionExpr
        });
        if let Some(identifier) = access
            .identifier()
            .filter(|_| is_of_this && evaluated_with == Some(target))
        {
            self.error(identifier, "Recursive property reference");
        }
    }

    fn check_argument_count(&mut self, access: Node<'a>, method: Node<'a>) {
        let Some(list) = access.argument_list() else {
            return;
        };
        let parameters: Vec<_> = method.parameters().collect();
        let count = access.arguments().count();
        let is_variadic = parameters.last().is_some_and(|last| {
            let ty = self.analysis.written_type(last.declared_type());
            ty.is(self.analysis.base.var_args)
        });
        if count < parameters.len() {
            if is_variadic && count == parameters.len() - 1 {
                return;
            }
            let start = access.arguments().last().map_or(list.start(), Node::start);
            for missing in &parameters[count..] {
                let missing = render::parameter(*missing);
                self.error(list, format!("Missing argument for `{missing}`"))
                    .at(start..list.end());
            }
        } else if count > parameters.len()
            && !is_variadic
            && let Some(last) = access.arguments().last()
        {
            let name = method.name().unwrap_or_default();
            let parameters = render::parameters(method);
            self.error(
                last,
                format!("Too many arguments for method `{name}{parameters}`"),
            );
        }
    }

    fn check_type_argument_count(&mut self, access: Node<'a>, method: Node<'a>) {
        let Some(list) = access.type_argument_list() else {
            return;
        };
        let parameters: Vec<_> = method.type_parameters().filter_map(Node::name).collect();
        let count = access.type_arguments().count();
        if count < parameters.len() {
            let missing: Vec<_> = parameters[count..]
                .iter()
                .map(|name| format!("`{name}`"))
                .collect();
            let (plural, missing) = match &*missing {
                [only] => ("", only.clone()),
                [first, second] => ("s", format!("{first} and {second}")),
                [first @ .., last] => ("s", format!("{}, and {last}", first.join(", "))),
                [] => return,
            };
            let start = access
                .type_arguments()
                .last()
                .map_or(list.start(), Node::start);
            self.error(list, format!("Missing type argument{plural} for {missing}"))
                .at(start..list.end());
        } else if let Some(first) = access.type_arguments().nth(parameters.len()) {
            let name = method.name().unwrap_or_default();
            let types = render::type_parameters(method);
            let parameters = render::parameters(method);
            self.error(
                first,
                format!("Too many type arguments for method `{name}{types}{parameters}`"),
            );
        }
    }

    /// Checks that a listing is not made into a list, nor a mapping into a map, for something
    /// that it has itself.
    fn check_conversion(&mut self, access: Node<'a>, target: Node<'a>) {
        let analysis = self.analysis;
        let base = &analysis.base;
        let Some(conversion) = access.expr().filter(|it| it.is(Kind::QualifiedAccess)) else {
            return;
        };
        let object = match conversion.name() {
            Some("toList") => base.listing,
            Some("toMap") => base.mapping,
            _ => return,
        };
        // A `Dynamic|Mapping` is converted because a `Dynamic` has none of a mapping's methods.
        let receiver = analysis.receiver_type(conversion, &Bindings::default());
        let receiver = analysis.non_null(&receiver);
        if receiver.is_unknown() || !analysis.is_subtype(&receiver, &Type::class(object)) {
            return;
        }
        let name = target.name().unwrap_or_default();
        let own = analysis.find_member(&Type::class(object), name, access.is_property_access());
        let Some(own) = own.and_then(|own| own.node()) else {
            return;
        };
        let signature =
            |node: Node<'_>| (render::parameters(node), render::ty(node.declared_type()));
        if signature(own) != signature(target) {
            return;
        }
        let Some((receiver, identifier)) = conversion.expr().zip(conversion.identifier()) else {
            return;
        };
        let message = format!(
            "`{}()` conversion is redundant",
            conversion.name().unwrap_or_default()
        );
        let fix = Fix::delete(
            "Remove conversion",
            conversion,
            receiver.end()..conversion.end(),
        );
        self.unnecessary(conversion, message)
            .at(identifier.start()..conversion.end())
            .fix(fix);
    }
}

/// Whether what an access stands for is found in `this`, by name or not.
pub(super) fn is_of_this(access: Node<'_>, scope: Scope) -> bool {
    match access.kind() {
        Kind::UnqualifiedAccess => scope == Scope::Member,
        Kind::QualifiedAccess => access.expr().is_some_and(|it| it.is(Kind::ThisExpr)),
        _ => false,
    }
}
