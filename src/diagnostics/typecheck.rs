//! Expressions whose value is not what is wanted where they are.

use std::cell::OnceCell;

use super::{Checker, Group, Severity};
use crate::{
    analysis::{Bindings, Type, TypeKind, Value},
    syntax::{Kind, Node},
};

/// An expression's value, which is only looked for if a condition asks.
struct LazyValue<'a> {
    expr: Node<'a>,
    value: OnceCell<Option<Value>>,
}

impl<'a> Checker<'_, 'a> {
    pub(super) fn check_expr_types(&mut self) {
        let bindings = Bindings::default();
        for expr in self.module.subtree().filter(|node| node.is_expr()) {
            // What is in these is checked in their place.
            if matches!(
                expr.kind(),
                Kind::ParenthesizedExpr | Kind::IfExpr | Kind::LetExpr
            ) {
                continue;
            }
            let expected = self.analysis.expected_type(expr, &bindings);
            if !expected.is_unknown() {
                self.check_expr_type(expr, &expected);
            }
        }
    }

    fn check_expr_type(&mut self, expr: Node<'a>, expected: &Type<'a>) {
        let actual = self.analysis.expr_type(expr);
        let value = LazyValue {
            expr,
            value: OnceCell::new(),
        };
        let mut failed = Vec::new();
        if self.fits(&actual, &value, expected, &mut failed) {
            return;
        }
        if failed.is_empty() {
            self.report_mismatch(expr, &actual, expected);
            return;
        }
        let conditions: Vec<_> = failed.iter().map(|it| on_one_line(it.text())).collect();
        let found = match self.value(&value) {
            Some(value) => value.to_string(),
            None => on_one_line(expr.text()),
        };
        self.error(
            expr,
            format!(
                "Constraint violation.\nRequired: {}\nFound: {found}",
                conditions.join(" || ")
            ),
        )
        .group(Group::TypeMismatch);
    }

    fn value<'v>(&self, lazy: &'v LazyValue<'a>) -> Option<&'v Value> {
        lazy.value
            .get_or_init(|| self.analysis.evaluate(lazy.expr, None))
            .as_ref()
    }

    /// Whether a value of type `actual` is certain to have the type that is expected.
    ///
    /// `failed` gets the conditions that are why it is not. Types and conditions are looked at
    /// together, since `Int|String(isEmpty)` takes no string for its first alternative nor
    /// `"foo"` for its second.
    fn fits(
        &self,
        actual: &Type<'a>,
        value: &LazyValue<'a>,
        expected: &Type<'a>,
        failed: &mut Vec<Node<'a>>,
    ) -> bool {
        let analysis = self.analysis;
        match (&actual.kind, &expected.kind) {
            (_, TypeKind::Alias(..)) => {
                analysis.through_alias(expected, true, |aliased| {
                    self.fits(actual, value, aliased, failed)
                }) && self.meets_conditions(value, expected, failed)
            }
            // It may be anything but null, so it fits what is more than that.
            _ if actual.is_alias(analysis.base.non_null) => {
                !analysis.non_null(expected).is_nothing()
            }
            (TypeKind::Alias(..), _) => analysis.through_alias(actual, true, |aliased| {
                self.fits(aliased, value, expected, failed)
            }),
            (TypeKind::Union(sides), _) => {
                self.fits(&sides.0, value, expected, failed)
                    && self.fits(&sides.1, value, expected, failed)
            }
            (_, TypeKind::Union(sides)) if !expected.is_literals() => {
                (self.fits(actual, value, &sides.0, failed)
                    || self.fits(actual, value, &sides.1, failed))
                    && self.meets_conditions(value, expected, failed)
            }
            _ => {
                (analysis.is_subtype(actual, expected) || analysis.has_unknown_parent(actual))
                    && match analysis
                        .failed_condition(expected, self.value_if_needed(value, expected))
                    {
                        Some(condition) => {
                            failed.push(condition);
                            false
                        }
                        None => true,
                    }
            }
        }
    }

    /// Whether the conditions around an alias or a union hold, which count for more than those
    /// in it.
    fn meets_conditions(
        &self,
        value: &LazyValue<'a>,
        expected: &Type<'a>,
        failed: &mut Vec<Node<'a>>,
    ) -> bool {
        let value = self.value_if_needed(value, expected);
        let Some(condition) = self.analysis.failed_condition(expected, value) else {
            return true;
        };
        failed.clear();
        failed.push(condition);
        false
    }

    fn value_if_needed<'v>(
        &self,
        lazy: &'v LazyValue<'a>,
        expected: &Type<'a>,
    ) -> Option<&'v Value> {
        expected.constraint?;
        self.value(lazy)
    }

    fn report_mismatch(&mut self, expr: Node<'a>, actual: &Type<'a>, expected: &Type<'a>) {
        let analysis = self.analysis;
        let is_only_null = || {
            analysis.is_nullable(actual)
                && analysis.is_subtype(&analysis.non_null(actual), expected)
        };
        // Short of an error the type system may just not know enough.
        let (what, severity) = if !analysis.overlaps(actual, expected) {
            ("Type", Severity::Error)
        } else if is_only_null() {
            ("Nullability", Severity::Warning)
        } else {
            ("Type", Severity::Warning)
        };
        self.report(
            expr,
            severity,
            format!("{what} mismatch.\nRequired: {expected}\nActual: {actual}"),
        )
        .group(Group::TypeMismatch);
    }
}

fn on_one_line(source: &str) -> String {
    let lines: Vec<_> = source.lines().map(str::trim).collect();
    lines.join(" ")
}
