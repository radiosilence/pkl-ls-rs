//! What the annotations of `pkl:base` say about a definition.

use super::Analysis;
use crate::{syntax::Node, workspace::Version};

/// What `@Deprecated` says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deprecation {
    pub message: Option<String>,
    /// The Pkl code to use instead.
    pub replace_with: Option<String>,
}

impl<'a> Analysis<'a> {
    /// The version of Pkl that a module, or the nearest it is made from, says it needs, or else
    /// that of the standard library.
    pub fn pkl_version(&self, module: Node<'a>) -> Version {
        self.with_supermodules(module)
            .into_iter()
            .chain([self.base.module])
            .find_map(|module| {
                let info = self.annotation(module, self.base.module_info)?;
                Version::parse(&value_of(info, "minPklVersion")?)
            })
            // The standard library is being edited. It is for the version that is to come.
            .unwrap_or(Version::new(u32::MAX, 0))
    }

    pub fn deprecation(&self, definition: Node<'a>) -> Option<Deprecation> {
        let annotation = self.annotation(definition, self.base.deprecated)?;
        Some(Deprecation {
            message: value_of(annotation, "message"),
            replace_with: value_of(annotation, "replaceWith"),
        })
    }

    fn annotation(&self, definition: Node<'a>, class: Node<'a>) -> Option<Node<'a>> {
        definition.annotations().find(|annotation| {
            // Few are of the class, and its name tells most of the others without a lookup.
            annotation
                .type_child()
                .filter(|ty| ty.name() == class.name())
                .and_then(|ty| self.type_definition(ty))
                == Some(class)
        })
    }
}

/// The string that a property of an annotation is given.
fn value_of(annotation: Node<'_>, name: &str) -> Option<String> {
    let property = annotation
        .object_body()?
        .properties()
        .find(|property| property.name() == Some(name))?;
    property.value()?.string_value()
}
