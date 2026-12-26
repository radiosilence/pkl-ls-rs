//! What the names in types stand for.

use std::ops::ControlFlow;

use super::Analysis;
use crate::syntax::{Kind, Node, unescape_identifier};

impl<'a> Analysis<'a> {
    /// The class, type alias, module or type parameter that a declared type names.
    pub fn type_definition(&self, declared: Node<'a>) -> Option<Node<'a>> {
        self.caches.type_names.get_or(declared, || {
            let name = declared.name()?;
            match declared.type_qualifier() {
                Some(module) => {
                    let module = self.type_module(module)?;
                    self.members(module).types.get(name).copied()
                }
                None => self.named_type(declared, name),
            }
        })
    }

    /// The module that the first name in `foo.Bar` stands for.
    pub fn type_module(&self, qualifier: Node<'a>) -> Option<Node<'a>> {
        let name = unescape_identifier(qualifier.text());
        self.import_named(qualifier.module(), name)?.single(self)
    }

    /// What a type's name stands for at some place, with an import followed to its module.
    pub fn named_type(&self, position: Node<'a>, name: &str) -> Option<Node<'a>> {
        let definition = self.type_or_import(position, name)?;
        if definition.is(Kind::Import) {
            self.import_target(definition)
        } else {
            Some(definition)
        }
    }

    /// Like [`Analysis::named_type`], but an import is itself.
    pub fn type_or_import(&self, position: Node<'a>, name: &str) -> Option<Node<'a>> {
        let mut found = None;
        let _ = self.each_type(position, Some(name), &mut |own, definition| {
            if own != name {
                return ControlFlow::Continue(());
            }
            found = Some(definition);
            ControlFlow::Break(())
        });
        found
    }

    /// Goes through everything a type can name, what is nearest first.
    ///
    /// `wanted` is the only name of interest, if there is one.
    pub fn each_type(
        &self,
        position: Node<'a>,
        wanted: Option<&str>,
        visit: &mut dyn FnMut(&str, Node<'a>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        // An object's methods can be nested, a class's cannot.
        for owner in position.upward() {
            if owner.kind().is_method() || owner.kind().is_type_def() {
                for parameter in owner.type_parameters() {
                    visit(parameter.name().unwrap_or_default(), parameter)?;
                }
            }
        }
        let module = position.module();
        for import in self
            .imports(module)
            .iter()
            .filter(|import| !import.node.is_glob())
        {
            visit(&import.name, import.node)?;
        }
        for definition in module.children_of(Kind::is_type_def) {
            visit(definition.name().unwrap_or_default(), definition)?;
        }
        let inherited = self
            .supermodule(module)
            .into_iter()
            .chain([self.base.module]);
        for module in inherited {
            let members = self.members(module);
            match wanted {
                Some(name) => {
                    if let Some(definition) = members.types.get(name) {
                        visit(name, *definition)?;
                    }
                }
                None => {
                    for (name, definition) in &members.types {
                        visit(name, *definition)?;
                    }
                }
            }
        }
        ControlFlow::Continue(())
    }

    /// Whether the name of an import is before the dot in `foo.Bar`, wherever that leads.
    pub fn is_imported(&self, qualifier: Node<'a>) -> bool {
        let name = unescape_identifier(qualifier.text());
        self.import_named(qualifier.module(), name)
            .is_some_and(|import| !import.node.is_glob())
    }

    /// Whether a declared type names something, or may once a module that is missing is there.
    pub fn may_name_type(&self, declared: Node<'a>) -> bool {
        if self.type_definition(declared).is_some() {
            return true;
        }
        match declared.type_qualifier() {
            Some(qualifier) => self
                .type_module(qualifier)
                .is_none_or(|module| self.inherits_unknown(module)),
            None => {
                let name = declared.name().unwrap_or_default();
                self.type_or_import(declared, name).is_some()
                    || self.inherits_unknown(declared.module())
            }
        }
    }

    /// Whether following a type alias leads back to one it has led to, which Pkl refuses even in
    /// type arguments.
    pub fn is_recursive(&self, alias: Node<'a>) -> bool {
        self.leads_back(alias, &mut Vec::new())
    }

    fn leads_back(&self, alias: Node<'a>, path: &mut Vec<Node<'a>>) -> bool {
        if path.contains(&alias) {
            return true;
        }
        self.caches.recursive_aliases.get_or(alias, || {
            path.push(alias);
            let mut rest: Vec<_> = alias.declared_type().into_iter().collect();
            let mut leads_back = false;
            while let Some(ty) = rest.pop().filter(|_| !leads_back) {
                leads_back = ty.is(Kind::DeclaredType)
                    && self
                        .type_definition(ty)
                        .filter(|it| it.is(Kind::TypeAlias))
                        .is_some_and(|next| self.leads_back(next, path));
                rest.extend(ty.types().chain(ty.type_arguments()));
            }
            path.pop();
            leads_back
        })
    }
}
