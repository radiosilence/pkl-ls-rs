//! Modifiers that are missing, conflict, or are out of place.

use super::{Checker, Fix, Group};
use crate::{
    syntax::{Kind, Node},
    workspace::Version,
};

/// The first version that has `const` on the members of objects.
const CONST_IN_OBJECTS: Version = Version::new(0, 27);

impl<'a> Checker<'_, 'a> {
    pub(super) fn check_modifiers(&mut self) {
        let version = self.analysis.pkl_version(self.module);
        let has_const_in_objects = version >= CONST_IN_OBJECTS;
        for node in self.module.subtree() {
            let Some((description, applicable)) = applicable(node) else {
                continue;
            };
            if self.lacks_local(node) {
                let name = node.identifier().unwrap_or(node);
                self.error(name, "Missing modifier 'local'")
                    .fix(Fix::add_modifier(
                        "Add modifier 'local'",
                        node,
                        name.text(),
                        Kind::Local,
                    ));
                continue;
            }
            let modifier = |kind| node.modifiers().find(|modifier| modifier.is(kind));
            if let Some(modifier) = modifier(Kind::Abstract) {
                self.check_abstract(node, modifier);
            }
            if let (Some(is_abstract), Some(is_open)) =
                (modifier(Kind::Abstract), modifier(Kind::Open))
            {
                self.error(is_abstract, "Modifier 'abstract' conflicts with 'open'");
                self.error(is_open, "Modifier 'open' conflicts with 'abstract'");
            }
            if let Some(modifier) = modifier(Kind::Const).filter(|_| node.kind().is_object_member())
            {
                if !has_const_in_objects {
                    self.error(
                        modifier,
                        format!(
                            "Modifier 'const' cannot be applied to object members in this Pkl \
                             version.\nRequired Pkl version: `{CONST_IN_OBJECTS}`. Detected Pkl \
                             version: `{version}`"
                        ),
                    )
                    .group(Group::UnsupportedFeature);
                } else if !node.is_local() {
                    self.error(
                        modifier,
                        "Modifier 'const' can only be applied to object members who are also \
                         'local'",
                    );
                }
            }
            for modifier in node.modifiers() {
                if !applicable.contains(&modifier.kind()) {
                    let name = modifier.text();
                    self.error(
                        modifier,
                        format!("Modifier '{name}' is not applicable to {description}"),
                    );
                }
            }
        }
    }

    /// Whether this adds something to an object, which only a local member can.
    fn lacks_local(&self, node: Node<'a>) -> bool {
        if node.is_local() || node.identifier().is_none() {
            return false;
        }
        let amends = || node.parent() == Some(self.module) && self.module.is_amends();
        match node.kind() {
            Kind::ObjectMethod => true,
            Kind::ObjectProperty => node.declared_type().is_some(),
            // Without either it gives a value to a property there is.
            Kind::ClassProperty => {
                amends() && (node.declared_type().is_some() || node.has_modifier(Kind::Hidden))
            }
            Kind::Class | Kind::TypeAlias | Kind::ClassMethod => amends(),
            _ => false,
        }
    }

    fn check_abstract(&mut self, node: Node<'a>, modifier: Node<'a>) {
        match node.kind() {
            Kind::ClassMethod => {
                let Some(owner) = node.owner().filter(|owner| !owner.is_abstract()) else {
                    return;
                };
                let kind = if owner.is(Kind::Module) {
                    "module"
                } else {
                    "class"
                };
                self.error(
                    modifier,
                    format!("Abstract method declared in a non-abstract {kind}"),
                );
            }
            Kind::ClassProperty => {
                let end = modifier.next_sibling().map_or(modifier.end(), Node::start);
                self.unnecessary(modifier, "Abstract modifier is ignored for properties")
                    .fix(Fix::delete(
                        "Remove abstract modifier",
                        node,
                        modifier.start()..end,
                    ));
            }
            _ => {}
        }
    }
}

/// What a declaration is called, and the modifiers it can have.
fn applicable(node: Node<'_>) -> Option<(&'static str, &'static [Kind])> {
    use Kind::{Abstract, Const, External, Fixed, Hidden, Local, Open};
    Some(match node.kind() {
        Kind::Module if node.is_amends() => ("amending modules", &[]),
        Kind::Module => ("modules", &[Abstract, Open]),
        Kind::Class => ("classes", &[Abstract, Open, External, Local]),
        Kind::TypeAlias => ("typealiases", &[External, Local]),
        Kind::ClassMethod => ("class methods", &[Abstract, External, Local, Const]),
        Kind::ClassProperty => (
            "class properties",
            &[Abstract, External, Hidden, Local, Fixed, Const],
        ),
        Kind::ObjectProperty => ("object properties", &[Local, Const]),
        Kind::ObjectMethod => ("object methods", &[Local, Const]),
        _ => return None,
    })
}
