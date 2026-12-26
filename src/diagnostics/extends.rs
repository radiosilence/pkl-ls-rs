//! What classes and modules extend, and what that asks of them.

use super::{Checker, Fix};
use crate::syntax::{Kind, Node};

impl<'a> Checker<'_, 'a> {
    pub(super) fn check_supertypes(&mut self) {
        for node in self.module.subtree() {
            match node.kind() {
                Kind::ExtendsOrAmends if !self.module.is_amends() => {
                    self.check_module_extends(node);
                }
                Kind::ClassExtends => self.check_class_extends(node),
                _ => {}
            }
        }
    }

    fn check_module_extends(&mut self, clause: Node<'a>) {
        let (Some(uri), Some(parent)) = (clause.module_uri(), self.analysis.import_target(clause))
        else {
            return;
        };
        self.check_is_extensible(uri, parent);
        self.check_implements(clause, self.module);
    }

    fn check_class_extends(&mut self, clause: Node<'a>) {
        let (Some(written), Some(class)) = (clause.type_child(), clause.parent()) else {
            return;
        };
        let mut aliases = Vec::new();
        let mut ty = written;
        let parent = loop {
            match ty.kind() {
                Kind::ModuleType => break self.module,
                Kind::DeclaredType => {
                    // What is not found is reported with every other type.
                    let Some(definition) = self.analysis.type_definition(ty) else {
                        return;
                    };
                    if !definition.is(Kind::TypeAlias) {
                        break definition;
                    }
                    let Some(aliased) = definition.declared_type() else {
                        return;
                    };
                    if aliases.contains(&definition) {
                        return;
                    }
                    aliases.push(definition);
                    ty = aliased;
                }
                _ => {
                    self.error(clause, format!("Cannot extend type '{}'", ty.text()));
                    return;
                }
            }
        };
        if self.check_is_extensible(clause, parent) {
            self.check_implements(clause, class);
        }
    }

    /// Checks that a class or module lets others extend it.
    fn check_is_extensible(&mut self, node: Node<'a>, parent: Node<'a>) -> bool {
        let name = self.name_of(parent);
        if parent.is(Kind::Class) && parent.is_external() {
            self.error(node, format!("Cannot extend external class '{name}'"));
            return false;
        }
        if parent.is_abstract_or_open() {
            return true;
        }
        let kind = if parent.is(Kind::Module) {
            "module"
        } else {
            "class"
        };
        let fixes = [Kind::Open, Kind::Abstract].map(|it| self.make(parent, it));
        let problem = self.error(node, format!("Cannot extend {kind} '{name}'"));
        problem.fixes.extend(fixes.into_iter().flatten());
        false
    }

    /// Checks that a class or module that is not abstract has everything it inherits defined.
    ///
    /// Only the first thing that is missing is reported, as Java and Kotlin do.
    fn check_implements(&mut self, clause: Node<'a>, definition: Node<'a>) {
        if definition.is_abstract() {
            return;
        }
        let Some(missing) = self.analysis.unimplemented(definition).into_iter().next() else {
            return;
        };
        let kind = if definition.is(Kind::Module) {
            "module"
        } else {
            "class"
        };
        let name = self.name_of(definition);
        let member = missing.name().unwrap_or_default();
        let lack = if missing.kind().is_method() {
            format!("implement method '{member}'")
        } else {
            format!("define a default value for property '{member}'")
        };
        let make_abstract = self.make(definition, Kind::Abstract);
        let problem = self.error(
            clause,
            format!("{kind} {name} is not abstract and does not {lack}"),
        );
        problem.fixes.extend(make_abstract);
        problem.fix(Fix::implement_members(definition));
    }

    fn name_of(&self, definition: Node<'a>) -> &'a str {
        match definition.name().filter(|_| definition.is(Kind::Class)) {
            Some(name) => name,
            None => self.analysis.file(definition).short_name(),
        }
    }

    /// Adds a modifier to a class or module, if its file can be changed.
    fn make(&self, definition: Node<'a>, modifier: Kind) -> Option<Fix<'a>> {
        let name = self.name_of(definition);
        let title = format!("Make '{name}' {}", modifier.text());
        self.analysis
            .file(definition)
            .is_editable()
            .then(|| Fix::add_modifier(title, definition, name, modifier))
    }
}
