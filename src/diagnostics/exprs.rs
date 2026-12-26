//! Expressions that do nothing, or can do nothing but fail.

use super::{Checker, Fix};
use crate::{
    analysis::Type,
    syntax::{Kind, Node},
};

impl<'a> Checker<'_, 'a> {
    pub(super) fn check_exprs(&mut self) {
        for node in self.module.subtree() {
            match node.kind() {
                Kind::TypeTestExpr => self.check_type_test(node),
                Kind::TypeCastExpr => self.check_type_cast(node),
                Kind::CoalesceExpr => {
                    self.check_null_handling(node, "Null coalescing is redundant");
                }
                Kind::NonNullExpr => {
                    self.check_null_handling(node, "Non-null assertion is redundant");
                }
                _ => {}
            }
        }
    }

    /// The type of the first operand, and the one that is written after the operator.
    fn compared_types(&self, node: Node<'a>) -> Option<(Type<'a>, Type<'a>)> {
        let ty = self.analysis.expr_type(node.expr()?);
        let written = self.analysis.written_type(Some(node.type_child()?));
        Some((ty, written))
    }

    /// Whether a value of one type may turn out to be of another.
    fn can_be(&self, ty: &Type<'a>, other: &Type<'a>) -> bool {
        self.analysis.is_subtype(other, ty) || self.analysis.overlaps(other, ty)
    }

    fn check_type_test(&mut self, node: Node<'a>) {
        let Some((ty, tested)) = self.compared_types(node) else {
            return;
        };
        let base = &self.analysis.base;
        let is_non_null = |ty: &Type<'a>| ty.is_alias(base.non_null);
        // `NonNull` is `Any` with a condition.
        let result = if is_non_null(&tested) {
            (!self.analysis.is_nullable(&ty) || is_non_null(&ty)).then_some(true)
        } else if ty.is_unknown() || self.analysis.is_constrained(&tested) {
            // Whether conditions hold is only known when the program runs.
            None
        } else if self.analysis.is_subtype(&ty, &tested) {
            Some(true)
        } else {
            (!self.can_be(&ty, &tested)).then_some(false)
        };
        if let Some(result) = result {
            self.warning(node, format!("Expression is always '{result}'"));
        }
    }

    fn check_type_cast(&mut self, node: Node<'a>) {
        let Some((ty, target)) = self.compared_types(node) else {
            return;
        };
        let Some(operator) = node.operator() else {
            return;
        };
        let range = operator.start()..node.end();
        if ty.is_unknown() {
            return;
        }
        if self.analysis.is_subtype(&ty, &target) {
            if !self.analysis.is_constrained(&target) {
                let fix = remove_from_operand("Remove type cast", node);
                self.unnecessary(node, "Type cast is redundant")
                    .at(range)
                    .fix(fix);
            }
        } else if !self.can_be(&ty, &target) {
            self.error(node, "Type cast cannot succeed").at(range);
        }
    }

    /// Checks that what `??` and `!!` are for can happen.
    fn check_null_handling(&mut self, node: Node<'a>, message: &str) {
        let (Some(operand), Some(operator)) = (node.expr(), node.operator()) else {
            return;
        };
        if !self.analysis.is_nullable(&self.analysis.expr_type(operand)) {
            let fix = remove_from_operand(&format!("Remove `{}`", operator.text()), node);
            self.unnecessary(node, message)
                .at(operator.start()..node.end())
                .fix(fix);
        }
    }
}

/// Leaves only the first operand.
fn remove_from_operand<'a>(title: &str, node: Node<'a>) -> Fix<'a> {
    let end = node.expr().map_or(node.end(), Node::end);
    Fix::delete(title, node, end..node.end())
}
