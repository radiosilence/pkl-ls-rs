//! What is not written but can be shown among the code: names of parameters, and types.

use lsp_types::{InlayHint, InlayHintKind, InlayHintLabel, Range};

use super::Request;
use crate::{
    analysis::{Element, Substitution, TypeKind},
    syntax::{Kind, Node},
};

/// A type that is longer is not shown.
const MAX_LENGTH: usize = 40;

impl<'a> Request<'a> {
    pub fn inlay_hints(&self, range: Range) -> Vec<InlayHint> {
        let range = self.offset(range.start)..self.offset(range.end);
        let mut hints = Vec::new();
        self.file.module().walk(|node| {
            if node.end() < range.start || range.end < node.start() {
                return false;
            }
            match node.kind() {
                Kind::ArgumentList => self.each_argument(node, &mut hints),
                Kind::Parameter => hints.extend(self.type_hint(node)),
                kind if kind.is_property() && says_too_little(node) => {
                    hints.extend(self.type_hint(node));
                }
                _ => {}
            }
            true
        });
        hints
    }

    /// Adds the name of the parameter to each argument that does not say as much itself.
    fn each_argument(&self, list: Node<'a>, hints: &mut Vec<InlayHint>) {
        let method = list
            .parent()
            .filter(|parent| parent.kind().is_access())
            .and_then(|access| self.analysis.access(access));
        let Some((Element::Node(method), _)) = method else {
            return;
        };
        let parameters: Vec<_> = method.parameters().collect();
        let is_variadic = |parameter: &Node<'a>| {
            self.analysis
                .written_type(parameter.declared_type())
                .is(self.analysis.base.var_args)
        };
        // The one parameter of a method such as `contains` goes without saying.
        if parameters.len() < 2 || parameters.last().is_some_and(is_variadic) {
            return;
        }
        for (argument, parameter) in list.exprs().zip(parameters) {
            let is_said = |name: &str| {
                let said = argument
                    .kind()
                    .is_access()
                    .then(|| argument.name())
                    .flatten();
                said.is_some_and(|said| said.eq_ignore_ascii_case(name))
            };
            let Some(name) = parameter.name().filter(|name| !is_said(name)) else {
                continue;
            };
            if argument.is(Kind::FunctionExpr) {
                continue;
            }
            let position = self.file.position(argument.start(), self.client.encoding);
            hints.push(InlayHint {
                position,
                label: InlayHintLabel::String(format!("{name}:")),
                kind: Some(InlayHintKind::PARAMETER),
                padding_right: Some(true),
                ..hint_at(position)
            });
        }
    }

    /// The type of something that is not given one.
    fn type_hint(&self, definition: Node<'a>) -> Option<InlayHint> {
        if definition.declared_type().is_some() {
            return None;
        }
        let name = definition.identifier()?;
        let ty = self
            .analysis
            .definition_type(definition, &Substitution::default());
        if matches!(
            ty.kind,
            TypeKind::Unknown | TypeKind::Nothing | TypeKind::Literal(_)
        ) {
            return None;
        }
        let ty = ty.to_string();
        if ty.len() > MAX_LENGTH {
            return None;
        }
        let position = self.file.position(name.end(), self.client.encoding);
        Some(InlayHint {
            label: InlayHintLabel::String(format!(": {ty}")),
            kind: Some(InlayHintKind::TYPE),
            ..hint_at(position)
        })
    }
}

/// Whether a property has a type that its value does not show at first sight.
fn says_too_little(property: Node<'_>) -> bool {
    let is_own = property.is_local() || property.is_const();
    is_own
        && property.value().is_some_and(|value| {
            !matches!(
                value.kind(),
                Kind::NewExpr
                    | Kind::ImportExpr
                    | Kind::NullExpr
                    | Kind::TrueExpr
                    | Kind::FalseExpr
                    | Kind::IntExpr
                    | Kind::FloatExpr
                    | Kind::StringExpr
                    | Kind::MultilineStringExpr
                    | Kind::TypeCastExpr
                    | Kind::FunctionExpr
            )
        })
}

fn hint_at(position: lsp_types::Position) -> InlayHint {
    InlayHint {
        position,
        label: InlayHintLabel::String(String::new()),
        kind: None,
        text_edits: None,
        tooltip: None,
        padding_left: None,
        padding_right: None,
        data: None,
    }
}
