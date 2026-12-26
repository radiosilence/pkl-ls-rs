//! The type an expression has to have for where it is.

use std::ops::ControlFlow;

use super::{Analysis, Bindings, Element, Lookup, Scope, Step, Substitution, Type, TypeKind};
use crate::syntax::{Kind, Node};

impl<'a> Analysis<'a> {
    /// The type that what surrounds an expression asks of it, which is unknown if it asks nothing.
    pub fn expected_type(&self, expr: Node<'a>, bindings: &Bindings<'a>) -> Type<'a> {
        self.expected_in_parent(expr, bindings, false)
    }

    /// Like [`Analysis::expected_type`], but a method's own type parameters are left in.
    pub fn declared_expected_type(&self, expr: Node<'a>) -> Type<'a> {
        self.expected_in_parent(expr, &Bindings::default(), true)
    }

    fn expected_in_parent(
        &self,
        expr: Node<'a>,
        bindings: &Bindings<'a>,
        keeps_variables: bool,
    ) -> Type<'a> {
        let Some(parent) = expr.parent() else {
            return Type::UNKNOWN;
        };
        let base = &self.base;
        let is_nth = |index| parent.exprs().nth(index) == Some(expr);
        let of_parent = || self.expected_in_parent(parent, bindings, keeps_variables);
        let of_other = || {
            let other = parent.exprs().find(|other| *other != expr);
            self.expr_type_with(other, bindings)
        };
        match parent.kind() {
            Kind::ObjectEntry if parent.key() == Some(expr) => {
                let object = self.to_class(&self.this_type(parent, bindings));
                match object {
                    Some(object) if object.is(base.listing) => Type::class(base.int),
                    Some(object) if object.is(base.mapping) => object.argument(0),
                    _ => Type::UNKNOWN,
                }
            }
            Kind::ObjectEntry => self
                .expected_converter(parent, bindings)
                .unwrap_or_else(|| self.expected_member_type(parent, bindings)),
            Kind::ObjectSpread => {
                let object = self.to_class(&self.this_type(parent, bindings));
                let ty = object.map_or_else(|| self.iterable(), |object| self.spreadable(&object));
                if parent.has(Kind::SpreadOrNull) {
                    self.nullable(ty)
                } else {
                    ty
                }
            }
            Kind::MemberPredicate if parent.key() == Some(expr) => Type::class(base.boolean),
            Kind::WhenGenerator | Kind::AndExpr | Kind::OrExpr | Kind::NotExpr => {
                Type::class(base.boolean)
            }
            Kind::ForGenerator => self.iterable(),
            Kind::ArgumentList => self.expected_argument(parent, expr, bindings, keeps_variables),
            Kind::SubscriptExpr if is_nth(0) => self.subscriptable(),
            Kind::SubscriptExpr => self.expected_key(&of_other()),
            Kind::PowerExpr if is_nth(0) => self.multipliable(),
            Kind::PowerExpr => Type::class(base.number),
            Kind::MultiplyExpr => self.expected_factor(&of_other()),
            Kind::AddExpr => self.expected_summand(&of_other()),
            Kind::CompareExpr => self.expected_comparable(&of_other()),
            Kind::PipeExpr if is_nth(0) => self.expected_piped(&of_other()),
            Kind::PipeExpr => Type::generic(base.function1, vec![of_other(), of_parent()]),
            Kind::IfExpr if is_nth(0) => Type::class(base.boolean),
            Kind::LetExpr if is_nth(0) => {
                let written = parent.let_parameter().and_then(Node::declared_type);
                self.type_of(written, &Substitution::of(bindings.clone()))
            }
            Kind::IfExpr | Kind::LetExpr | Kind::ParenthesizedExpr => of_parent(),
            Kind::ReadExpr | Kind::ThrowExpr => Type::class(base.string),
            Kind::NegateExpr => self.multipliable(),
            kind if kind.is_expr() => Type::UNKNOWN,
            _ => self.expected_member_type(parent, bindings),
        }
    }

    /// The type of a function that a renderer uses for a class or a property,
    /// which the declared types leave open.
    fn expected_converter(&self, entry: Node<'a>, bindings: &Bindings<'a>) -> Option<Type<'a>> {
        let property = entry.enclosing(Kind::is_property)?.name()?;
        let is_converter = property == "converters";
        if !is_converter && property != "convertPropertyTransformers" {
            return None;
        }
        let class = Type::class(self.renderer_key_class(entry, bindings)?);
        let result = if is_converter {
            Type::class(self.base.any)
        } else {
            class.clone()
        };
        Some(Type::generic(self.base.function1, vec![class, result]))
    }

    /// The type of a parameter, from a call's arguments.
    fn expected_argument(
        &self,
        arguments: Node<'a>,
        argument: Node<'a>,
        bindings: &Bindings<'a>,
        keeps_variables: bool,
    ) -> Type<'a> {
        let parameters = arguments
            .parent()
            .and_then(|access| self.parameter_types(access, bindings, keeps_variables));
        let Some(parameters) = parameters else {
            return Type::UNKNOWN;
        };
        // Only as many are looked at as there are parameters, since a list can have thousands.
        let mut own = parameters.iter().zip(arguments.exprs());
        match (own.find(|(_, own)| *own == argument), parameters.last()) {
            (Some((parameter, _)), _) if !parameter.is(self.base.var_args) => parameter.clone(),
            (_, Some(last)) if last.is(self.base.var_args) => last.argument(0),
            _ => Type::UNKNOWN,
        }
    }

    /// The types of the parameters of the method that an access calls.
    fn parameter_types(
        &self,
        access: Node<'a>,
        bindings: &Bindings<'a>,
        keeps_variables: bool,
    ) -> Option<Vec<Type<'a>>> {
        let receiver = self.called_type(access, bindings)?;
        let receiver = self.this_in_call(Some(access), &receiver);
        self.parameter_types_of(access, &receiver, bindings, keeps_variables)
    }

    /// What `this` is in the signature of a method that is called on a value of some type.
    pub(super) fn this_in_call(&self, access: Option<Node<'a>>, receiver: &Type<'a>) -> Type<'a> {
        // A call with `?.` is not made on null, nor is the function that `ifNonNull()` takes.
        let is_never_null = |it: Node<'a>| it.is_null_safe() || it.name() == Some("ifNonNull");
        if access.is_some_and(is_never_null) {
            self.non_null(receiver)
        } else {
            receiver.clone()
        }
    }

    fn parameter_types_of(
        &self,
        access: Node<'a>,
        receiver: &Type<'a>,
        bindings: &Bindings<'a>,
        keeps_variables: bool,
    ) -> Option<Vec<Type<'a>>> {
        let unaliased = self.unaliased(receiver);
        // Each alternative can have its own method of the name.
        if let TypeKind::Union(sides) = &unaliased.kind
            && access.is(Kind::QualifiedAccess)
            && !unaliased.is_literals()
        {
            let of = |side| self.parameter_types_of(access, side, bindings, keeps_variables);
            return match (of(&sides.0), of(&sides.1)) {
                (Some(left), Some(right)) => {
                    let pairs = left.into_iter().zip(right);
                    Some(pairs.map(|(left, right)| self.union(left, right)).collect())
                }
                (left, right) => left.or(right),
            };
        }
        let lookup = Lookup {
            bindings: bindings.clone(),
            ..Lookup::named(access.name()?, false)
        };
        let mut types = None;
        let visit = &mut |step: Step<'_, 'a>| {
            let Step::Element {
                element: Element::Node(method),
                bindings,
                ..
            } = step
            else {
                return ControlFlow::Continue(());
            };
            let bindings = if keeps_variables {
                Bindings::default()
            } else {
                self.with_type_arguments(bindings, Some(access), method)
            };
            let substitution = Substitution {
                bindings,
                keeps_variables,
                this: Some(receiver.clone()),
            };
            let parameters = method.parameters();
            types = Some(
                parameters
                    .map(|parameter| self.type_of(parameter.declared_type(), &substitution))
                    .collect(),
            );
            ControlFlow::Break(())
        };
        let _ = if access.is(Kind::UnqualifiedAccess) {
            self.each_in_scope(access, Some(receiver), &lookup, visit)
        } else {
            self.each_member(receiver, &lookup, visit)
        };
        types
    }

    /// The type of what a method is called on, whether or not that is written.
    pub fn called_type(&self, access: Node<'a>, bindings: &Bindings<'a>) -> Option<Type<'a>> {
        if !access.is(Kind::UnqualifiedAccess) {
            return Some(self.receiver_type(access, bindings));
        }
        match self.access(access)? {
            (element, Scope::Lexical) => Some(self.this_type(element.node()?.parent()?, bindings)),
            (_, Scope::Member) => Some(self.this_type(access, bindings)),
            (_, Scope::Base) => Some(Type::UNKNOWN),
        }
    }

    /// The type of `y` in `x[y]`, for the type of `x`.
    fn expected_key(&self, subject: &Type<'a>) -> Type<'a> {
        let base = &self.base;
        self.for_alternatives(subject, &|class| {
            let is_any = |classes: &[Node<'a>]| classes.iter().any(|it| class.is(*it));
            if is_any(&[base.string, base.list, base.set, base.listing, base.bytes]) {
                Type::class(base.int)
            } else if is_any(&[base.map, base.mapping]) {
                class.argument(0)
            } else if matches!(class.kind, TypeKind::Class(it, _) if self.is_reference(it)) {
                self.reference_key_type(class)
            } else {
                Type::UNKNOWN
            }
        })
    }

    /// What can be multiplied with, or divided by, a value of some type.
    fn expected_factor(&self, other: &Type<'a>) -> Type<'a> {
        let base = &self.base;
        self.for_alternatives(other, &|class| {
            let amount = [base.duration, base.data_size]
                .into_iter()
                .find(|it| class.is(*it));
            match amount {
                Some(amount) => self.union(Type::class(base.number), Type::class(amount)),
                None => self.multipliable(),
            }
        })
    }

    /// What can be added to, or taken from, a value of some type.
    fn expected_summand(&self, other: &Type<'a>) -> Type<'a> {
        let base = &self.base;
        self.for_alternatives(other, &|class| {
            let is_any = |classes: &[Node<'a>]| classes.iter().any(|it| class.is(*it));
            if let Some(same) = self.scalar(class) {
                same
            } else if is_any(&[base.bytes]) {
                Type::class(base.bytes)
            } else if is_any(&[base.list, base.set, base.collection]) {
                Type::class(base.collection)
            } else if is_any(&[base.map]) {
                Type::class(base.map)
            } else {
                self.addable()
            }
        })
    }

    /// What can be compared with a value of some type by `<` and the like.
    fn expected_comparable(&self, other: &Type<'a>) -> Type<'a> {
        self.for_alternatives(other, &|class| {
            self.scalar(class)
                .unwrap_or_else(|| self.written_type(self.base.comparable.declared_type()))
        })
    }

    /// The type of `x` in `x |> f`, for the type of `f`.
    fn expected_piped(&self, function: &Type<'a>) -> Type<'a> {
        self.for_alternatives(function, &|class| {
            if class.is(self.base.function1) {
                class.argument(0)
            } else {
                Type::UNKNOWN
            }
        })
    }

    /// The type of what goes with a string, a number, a duration or a data size.
    fn scalar(&self, class: &Type<'a>) -> Option<Type<'a>> {
        let base = &self.base;
        if [base.int, base.float, base.number]
            .iter()
            .any(|number| class.is(*number))
        {
            return Some(Type::class(base.number));
        }
        [base.string, base.duration, base.data_size]
            .into_iter()
            .find(|own| class.is(*own))
            .map(Type::class)
    }

    /// The union of an answer for each alternative of a type.
    fn for_alternatives(&self, ty: &Type<'a>, answer: &dyn Fn(&Type<'a>) -> Type<'a>) -> Type<'a> {
        let ty = self.unaliased(ty);
        if ty.is_literals() {
            return answer(&Type::class(self.base.string));
        }
        match &ty.kind {
            TypeKind::Union(sides) => self.union(
                self.for_alternatives(&sides.0, answer),
                self.for_alternatives(&sides.1, answer),
            ),
            _ => answer(&ty),
        }
    }
}
