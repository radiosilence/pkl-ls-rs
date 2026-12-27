//! Definitions as code: how each looks without its value or body.

use super::Request;
use crate::{
    analysis::{Substitution, Type},
    render,
    syntax::{Kind, Node},
};

impl<'a> Request<'a> {
    /// `used_as` is the type it has where it is used, which can be known better than where it is
    /// defined.
    pub(super) fn signature(&self, definition: Node<'a>, used_as: Option<Type<'a>>) -> String {
        let modifiers: String = definition
            .modifiers()
            .map(|modifier| format!("{} ", modifier.text()))
            .collect();
        let name = definition.identifier().map_or("_", Node::text);
        match definition.kind() {
            Kind::Module => {
                let mut signature = format!(
                    "{modifiers}module {}",
                    self.analysis.file(definition).module_name()
                );
                if let Some(clause) = definition.extends_or_amends()
                    && let Some(uri) = clause.module_uri()
                {
                    let verb = if definition.is_amends() {
                        "amends"
                    } else {
                        "extends"
                    };
                    signature += &format!(" {verb} {}", uri.text());
                }
                signature
            }
            Kind::Class => {
                let parameters = render::type_parameters(definition);
                let superclass = definition
                    .superclass_type()
                    .map(|ty| format!(" extends {}", render::ty(Some(ty))));
                format!(
                    "{modifiers}class {name}{parameters}{}",
                    superclass.unwrap_or_default()
                )
            }
            Kind::TypeAlias => {
                let parameters = render::type_parameters(definition);
                let aliased = definition.declared_type().map(on_one_line);
                format!(
                    "{modifiers}typealias {name}{parameters} = {}",
                    aliased.unwrap_or_default()
                )
            }
            Kind::Import => {
                let ty = self.type_as_text(definition, used_as);
                format!("{}: {ty}", on_one_line(definition))
            }
            Kind::TypeParameter => on_one_line(definition),
            kind if kind.is_method() => {
                let generics = render::type_parameters(definition);
                let parameters = render::parameters(definition);
                let result = self.type_as_text(definition, used_as);
                format!("{modifiers}function {name}{generics}{parameters}: {result}")
            }
            _ => format!(
                "{modifiers}{name}: {}",
                self.type_as_text(definition, used_as)
            ),
        }
    }

    /// The type of a definition as it is written, unless more is known of it.
    fn type_as_text(&self, definition: Node<'a>, used_as: Option<Type<'a>>) -> String {
        let own = self
            .analysis
            .definition_type(definition, &Substitution::default());
        // Without a written type, where it is used says all there is to say.
        let ty = used_as.filter(|ty| !ty.is_unknown() || definition.declared_type().is_none());
        let is_known_better = ty.as_ref().is_some_and(|ty| *ty != own);
        let written = definition.declared_type().filter(|written| {
            // What `this` is depends on where it is written, so it says little elsewhere.
            !is_known_better && !written.subtree().any(|part| part.is(Kind::ThisType))
        });
        match written {
            Some(written) => on_one_line(written),
            None => ty.unwrap_or(own).to_string(),
        }
    }
}

/// The source of a node with each line break, and the indentation after it, made a space.
fn on_one_line(node: Node<'_>) -> String {
    let lines: Vec<_> = node.text().lines().map(str::trim).collect();
    lines.join(" ")
}
