//! Expressions other than strings and member access.

use super::{
    Break, Builder, Doc, Node, NodeKind as K, T, indent_after_first_line, join::push_break,
};

impl<'s> Builder<'s, '_> {
    /// `throw(…)`, `trace(…)` or `read(…)`.
    pub(super) fn keyword_call(&self, children: &[Node]) -> Doc<'s> {
        Doc::group(self.join_with(
            children,
            |previous, next| self.padding(previous, next, Break::Never),
            |node, _| self.indented_if(node.kind.is_expression(), node),
        ))
    }

    pub(super) fn parenthesized_expression(&self, children: &[Node]) -> Doc<'s> {
        Doc::group(self.join_with(
            children,
            |previous, next| self.padding(previous, next, self.space_or_line()),
            |node, _| self.indented_if(!(node.is(T::LParen) || node.is(T::RParen)), node),
        ))
    }

    /// Operators of the same precedence, which wrap together: before each operator but `-`, which
    /// at the start of a line would be a sign.
    pub(super) fn binary_expression(&self, node: &Node) -> Doc<'s> {
        let children = self.children(node);
        let operands = self.tree.flatten(node);
        let is_operator = |node: &Node| matches!(node.kind, K::Operator(_));
        let separator = self.kept_line(self.has_line_around(children, is_operator));
        let docs = self.join_by(&operands, |previous, next| {
            match (previous.kind, next.kind) {
                (K::Operator(T::Minus), _) => separator,
                (K::Operator(_), _) | (_, K::Operator(T::Minus)) => Break::Space,
                _ => separator,
            }
        });
        let is_whole_chain = children.len() == operands.len();
        Doc::group(indent_after_first_line(docs, is_whole_chain))
    }

    pub(super) fn function_literal(&self, children: &[Node]) -> Doc<'s> {
        let arrow = children
            .iter()
            .position(|child| child.is(T::Arrow))
            .unwrap_or(children.len());
        let (parameters, body) = children.split_at(arrow);
        let hugs_arrow = children
            .last()
            .is_some_and(|last| self.body_hugs_arrow(self.children(last)));
        let separator = if hugs_arrow {
            Break::Space
        } else {
            self.space_or_line()
        };
        let mut docs = self.join(parameters, separator);
        if let (Some(previous), Some(arrow)) = (parameters.last(), body.first()) {
            let mut rest = Vec::new();
            push_break(&mut rest, self.separator(previous, arrow, separator));
            rest.extend(self.join(body, separator));
            docs.push(Doc::group(rest));
        }
        Doc::group(docs)
    }

    pub(super) fn function_literal_body(&self, children: &[Node]) -> Doc<'s> {
        let docs = self.join(children, Break::Never);
        if self.body_hugs_arrow(children) {
            Doc::group(docs)
        } else {
            Doc::Indent(docs)
        }
    }

    /// Whether the expression of a function's body opens on the line of the arrow.
    fn body_hugs_arrow(&self, body: &[Node]) -> bool {
        body.iter()
            .find(|child| child.kind.is_expression())
            .is_some_and(|expression| expression.kind.hugs_previous())
    }

    /// `if` and `else`, for the caller to group: a chain of them is one group.
    pub(super) fn if_expression(&self, node: &Node) -> Vec<Doc<'s>> {
        let separator = self.kept_line(node.span.first_line < node.span.last_line);
        self.join_by(self.children(node), |_, next| {
            let is_else_if = next.kind == K::IfElse
                && self
                    .children(next)
                    .first()
                    .is_some_and(|child| child.kind == K::IfExpr);
            if is_else_if { Break::Space } else { separator }
        })
    }

    pub(super) fn if_header(&self, children: &[Node]) -> Doc<'s> {
        Doc::group(self.join_by(children, |_, next| {
            if next.kind == K::IfCondition {
                Break::Space
            } else {
                self.space_or_line()
            }
        }))
    }

    pub(super) fn if_else(&self, children: &[Node]) -> Doc<'s> {
        match children {
            [only] if only.kind == K::IfExpr => Doc::Concat(self.if_expression(only)),
            _ => Doc::Indent(self.join(children, Break::Never)),
        }
    }

    /// `let` and what it is in, for the caller to group: a run of them is one group, on one level
    /// of indentation.
    pub(super) fn let_expression(&self, node: &Node) -> Vec<Doc<'s>> {
        let children = self.children(node);
        let separator = self.kept_line(node.span.first_line < node.span.last_line);
        let ends_with_let = children
            .last()
            .is_some_and(|child| child.kind == K::LetExpr);
        self.join_with(
            children,
            |_, next| {
                if next.kind == K::LetParameterDefinition {
                    Break::Space
                } else {
                    separator
                }
            },
            |node, _| match node.kind {
                K::LetExpr => Doc::Concat(self.let_expression(node)),
                kind => {
                    let is_body = kind.is_expression() || kind.is_affix();
                    self.indented_if(is_body && !ends_with_let, node)
                }
            },
        )
    }
}
