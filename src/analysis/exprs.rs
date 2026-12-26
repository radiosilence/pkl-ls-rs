//! The types of expressions.

use super::{Analysis, Bindings, Lookup, Substitution, Task, Type, TypeKind};
use crate::syntax::{Kind, Node};

impl<'a> Analysis<'a> {
    pub fn expr_type(&self, expr: Node<'a>) -> Type<'a> {
        self.expr_type_with(Some(expr), &Bindings::default())
    }

    /// The type of an expression inside a definition whose type parameters are bound.
    pub(super) fn expr_type_with(
        &self,
        expr: Option<Node<'a>>,
        bindings: &Bindings<'a>,
    ) -> Type<'a> {
        let Some(expr) = expr.filter(|expr| expr.is_expr()) else {
            return Type::UNKNOWN;
        };
        let compute = || {
            self.once(expr, Task::Expr, || self.compute_expr_type(expr, bindings))
                .unwrap_or(Type::UNKNOWN)
        };
        if bindings.is_empty() {
            return self.caches.exprs.get_or(expr, compute);
        }
        compute()
    }

    fn compute_expr_type(&self, expr: Node<'a>, bindings: &Bindings<'a>) -> Type<'a> {
        let base = &self.base;
        let of = |expr| self.expr_type_with(expr, bindings);
        let nth = |index| of(expr.exprs().nth(index));
        match expr.kind() {
            Kind::UnqualifiedAccess => {
                let Some(name) = expr.name() else {
                    return Type::UNKNOWN;
                };
                let this = self.this_type(expr, bindings);
                let lookup = Lookup {
                    bindings: bindings.clone(),
                    ..Lookup::named(name, expr.is_property_access())
                };
                let mut query = self.query(name, Some(expr), this.clone());
                query.caller = bindings.clone();
                let _ =
                    self.each_in_scope(expr, Some(&this), &lookup, &mut |step| query.step(step));
                query.found().unwrap_or(Type::UNKNOWN)
            }
            Kind::QualifiedAccess | Kind::SuperAccess => {
                let Some(name) = expr.name() else {
                    return Type::UNKNOWN;
                };
                let receiver = self.receiver_type(expr, bindings);
                let mut query = self.query(name, Some(expr), receiver.clone());
                query.caller = bindings.clone();
                self.member_type(&receiver, expr.is_property_access(), query)
            }
            Kind::StringExpr | Kind::MultilineStringExpr => expr
                .string_value()
                .map_or(Type::class(base.string), Type::literal),
            Kind::IntExpr => Type::class(base.int),
            Kind::FloatExpr => Type::class(base.float),
            Kind::NullExpr => Type::class(base.null),
            Kind::TrueExpr
            | Kind::FalseExpr
            | Kind::EqualityExpr
            | Kind::CompareExpr
            | Kind::AndExpr
            | Kind::OrExpr
            | Kind::NotExpr
            | Kind::TypeTestExpr => Type::class(base.boolean),
            Kind::AmendExpr => self.amended(&of(expr.expr())),
            Kind::NewExpr => self.instantiated(&match expr.type_child() {
                Some(written) => self.type_of(Some(written), &Substitution::of(bindings.clone())),
                None => self.expected_type(expr, bindings),
            }),
            Kind::ThisExpr => self.this_type(expr, bindings),
            Kind::ModuleExpr => self.definition_type(expr.module(), &Substitution::default()),
            Kind::SubscriptExpr => self.subscripted_type(&nth(0), || nth(1)),
            Kind::SuperSubscriptExpr => {
                self.subscripted_type(&self.this_type(expr, bindings), || nth(0))
            }
            Kind::TypeCastExpr => {
                self.type_of(expr.type_child(), &Substitution::of(bindings.clone()))
            }
            Kind::NegateExpr => self.negated_type(&nth(0)),
            Kind::AddExpr | Kind::MultiplyExpr => {
                let operator = expr.operator().map(Node::kind);
                self.arithmetic_type(&nth(0), operator, &nth(1))
            }
            Kind::PowerExpr => self.power_type(&nth(0), expr.exprs().nth(1)),
            Kind::LetExpr => nth(1),
            Kind::ThrowExpr => Type::NOTHING,
            Kind::TraceExpr | Kind::ParenthesizedExpr => nth(0),
            Kind::ImportExpr => self.import_type(expr, &Substitution::default()),
            Kind::ReadExpr => self.read_type(expr),
            Kind::IfExpr => self.union(nth(1), nth(2)),
            Kind::CoalesceExpr => self.union(self.non_null(&nth(0)), nth(1)),
            Kind::NonNullExpr => self.non_null(&nth(0)),
            Kind::PipeExpr => {
                let function = self.to_class(&nth(1)).filter(|class| match class.kind {
                    TypeKind::Class(class, _) => self.is_function(class),
                    _ => false,
                });
                let result = function.and_then(|function| function.arguments().last().cloned());
                result.unwrap_or(Type::UNKNOWN)
            }
            Kind::FunctionExpr => {
                let substitution = Substitution::of(bindings.clone());
                let parameters = expr.parameters();
                let signature = parameters
                    .map(|parameter| self.type_of(parameter.declared_type(), &substitution))
                    .chain([of(expr.expr())]);
                self.function_type(signature.collect())
            }
            _ => Type::UNKNOWN,
        }
    }

    /// The type of `x[y]`.
    fn subscripted_type(&self, subject: &Type<'a>, key: impl FnOnce() -> Type<'a>) -> Type<'a> {
        let base = &self.base;
        let Some(class) = self.to_class(subject) else {
            return Type::UNKNOWN;
        };
        let is_any = |classes: &[Node<'a>]| classes.iter().any(|it| class.is(*it));
        if is_any(&[base.string]) {
            Type::class(base.string)
        } else if is_any(&[base.list, base.set, base.listing]) {
            class.argument(0)
        } else if is_any(&[base.map, base.mapping]) {
            class.argument(1)
        } else if is_any(&[base.bytes]) {
            self.definition_type(base.uint8, &Substitution::default())
        } else if matches!(class.kind, TypeKind::Class(it, _) if self.is_reference(it)) {
            self.subscripted_reference(&class, &key())
        } else {
            Type::UNKNOWN
        }
    }

    fn negated_type(&self, operand: &Type<'a>) -> Type<'a> {
        let base = &self.base;
        [
            base.int,
            base.float,
            base.number,
            base.duration,
            base.data_size,
        ]
        .into_iter()
        .find(|class| {
            self.to_class(operand)
                .is_some_and(|operand| operand.is(*class))
        })
        .map_or(Type::UNKNOWN, Type::class)
    }

    /// The type of `x ** y`, for the type of `x`.
    fn power_type(&self, subject: &Type<'a>, exponent: Option<Node<'a>>) -> Type<'a> {
        let base = &self.base;
        let Some(class) = self.to_class(subject) else {
            return Type::UNKNOWN;
        };
        if class.is(base.int) {
            // It is a `Float` if the exponent is negative.
            return match exponent {
                Some(exponent) if exponent.is(Kind::IntExpr) => class,
                _ => Type::UNKNOWN,
            };
        }
        [base.float, base.number, base.duration, base.data_size]
            .into_iter()
            .find(|it| class.is(*it))
            .map_or(Type::UNKNOWN, Type::class)
    }

    /// The type of `+`, `-`, `*`, `/`, `~/` and `%`, which is unknown where it can be more than one.
    fn arithmetic_type(
        &self,
        left: &Type<'a>,
        operator: Option<Kind>,
        right: &Type<'a>,
    ) -> Type<'a> {
        let base = &self.base;
        if let (TypeKind::Literal(left), Some(Kind::Plus), TypeKind::Literal(right)) =
            (&left.kind, operator, &right.kind)
        {
            return Type::literal(format!("{left}{right}"));
        }
        let (Some(left), Some(right)) = (self.to_class(left), self.to_class(right)) else {
            return Type::UNKNOWN;
        };
        let is_number = |ty: &Type<'a>| {
            [base.int, base.float, base.number]
                .iter()
                .any(|it| ty.is(*it))
        };
        let is_amount = |ty: &Type<'a>| ty.is(base.duration) || ty.is(base.data_size);
        let is_collection = |ty: &Type<'a>| ty.is(base.list) || ty.is(base.set);
        let argument = |index| self.union(left.argument(index), right.argument(index));
        match operator {
            Some(Kind::Slash) if is_number(&left) && is_number(&right) => Type::class(base.float),
            Some(Kind::IntDivide) if is_number(&left) && is_number(&right) => Type::class(base.int),
            Some(_) if is_number(&left) && is_number(&right) => {
                if left.is(base.float) || right.is(base.float) {
                    Type::class(base.float)
                } else if left.is(base.int) && right.is(base.int) {
                    Type::class(base.int)
                } else {
                    Type::class(base.number)
                }
            }
            Some(Kind::Plus | Kind::Minus) if is_amount(&left) && left.kind == right.kind => left,
            Some(Kind::Star | Kind::Slash | Kind::Percent)
                if is_amount(&left) && is_number(&right) =>
            {
                left
            }
            Some(Kind::Star) if is_number(&left) && is_amount(&right) => right,
            Some(Kind::Plus) => {
                if (left.is(base.string) && right.is(base.string))
                    || (left.is(base.bytes) && right.is(base.bytes))
                {
                    left
                } else if let TypeKind::Class(class, _) = left.kind
                    && is_collection(&left)
                    && is_collection(&right)
                {
                    Type::generic(class, vec![argument(0)])
                } else if left.is(base.map) && right.is(base.map) {
                    Type::generic(base.map, vec![argument(0), argument(1)])
                } else {
                    Type::UNKNOWN
                }
            }
            _ => Type::UNKNOWN,
        }
    }

    /// The type of `read(…)`, going by how the URI starts.
    fn read_type(&self, expr: Node<'a>) -> Type<'a> {
        // The scheme is often followed by `+`.
        let uri = expr.expr().and_then(|uri| {
            if uri.is(Kind::AddExpr) {
                uri.expr()
            } else {
                Some(uri)
            }
        });
        let start = uri
            .filter(|uri| uri.is(Kind::StringExpr))
            .and_then(|uri| uri.child_of(Kind::StringPart))
            .map(|start| start.text().to_ascii_lowercase());
        let string = Type::class(self.base.string);
        let resource = Type::class(self.base.resource);
        let is_any = |start: &str, schemes: &[&str]| schemes.iter().any(|it| start.starts_with(it));
        let content = match start.as_deref() {
            // By convention `secret:` gives a string, as the other two do.
            Some(start) if is_any(start, &["env:", "prop:", "secret:"]) => string,
            Some(start)
                if is_any(start, &["file:", "http:", "https:", "modulepath:"])
                    || !start.contains(':') =>
            {
                resource
            }
            _ => self.union(string, resource),
        };
        if expr.has(Kind::ReadOrNull) {
            self.nullable(content)
        } else if expr.has(Kind::ReadGlob) {
            Type::generic(
                self.base.mapping,
                vec![Type::class(self.base.string), content],
            )
        } else {
            content
        }
    }
}
