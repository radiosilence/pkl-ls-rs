//! What a member of a module that has no written type is, going by its value.
//!
//! Members are bound late: what amends or extends a module can replace any of them, and the values
//! made from it change along. So a value only counts for the very module it is written in, as that
//! is when it is read or imported by itself. What that module inherits was written for others too,
//! and is judged by what holds for all of them.

use rustc_hash::FxHashMap;

use super::{Analysis, Bindings, Substitution, Task, Type};
use crate::syntax::{Kind, Node};

impl<'a> Analysis<'a> {
    /// One that goes by written types, and by the values that nothing can replace.
    fn strict(&self) -> &Self {
        match self.shown {
            Some(file) => self
                .strict
                .get_or_init(|| Box::new(Self::new(self.workspace, file))),
            None => self,
        }
    }

    /// Whether the type of a member depends on the module it is asked about.
    fn is_late_bound(&self, member: Node<'a>) -> bool {
        self.shown.is_some()
            && matches!(member.kind(), Kind::ClassProperty | Kind::ClassMethod)
            && member.declared_type().is_none()
            && !member.is_local()
            && member.owner().is_some_and(|owner| owner.is(Kind::Module))
    }

    /// Whether a property without a type inherits one.
    fn inherits_type(&self, property: Node<'a>) -> bool {
        let members = self.members(property.module());
        property
            .name()
            .and_then(|name| members.properties.get(name))
            .is_some_and(|definition| definition.declared_type().is_some())
    }

    /// The type of a member for the module it is written in, if it depends on that.
    pub(super) fn late_bound_type(
        &self,
        member: Node<'a>,
        substitution: &Substitution<'a>,
    ) -> Option<Type<'a>> {
        if !self.is_late_bound(member) {
            return None;
        }
        if member.kind().is_method() {
            return Some(self.expr_type_with(member.value(), &substitution.bindings));
        }
        let name = member.name()?;
        (!self.inherits_type(member)).then(|| self.type_of_value(member.module(), name))
    }

    /// The type a definition has where it is used.
    pub fn type_in_use(
        &self,
        access: Option<Node<'a>>,
        definition: Node<'a>,
        substitution: &Substitution<'a>,
    ) -> Type<'a> {
        let is_property = definition.kind().is_property();
        if !self.is_late_bound(definition) || is_property && self.inherits_type(definition) {
            return self.definition_type(definition, substitution);
        }
        match access.and_then(|access| self.module_used(access, definition)) {
            Some(module) if is_property => {
                self.type_of_value(module, definition.name().unwrap_or_default())
            }
            Some(module) if definition.module() == module => {
                self.expr_type_with(definition.value(), &substitution.bindings)
            }
            _ => self.strict().definition_type(definition, substitution),
        }
    }

    /// The type of the value that a module has for a property without a type.
    fn type_of_value(&self, module: Node<'a>, name: &str) -> Type<'a> {
        let Some((owner, property)) = self.value_in(module, name) else {
            return Type::UNKNOWN;
        };
        let ty = self
            .reading(module, owner)
            .expr_type_with(property.value(), &Bindings::default());
        // What is null at first is there to be replaced.
        if ty.is(self.base.null) && !property.is_fixed_or_const() {
            Type::UNKNOWN
        } else {
            ty
        }
    }

    /// What judges code of `owner` that `module` is or inherits from.
    fn reading(&self, module: Node<'a>, owner: Node<'a>) -> &Self {
        if owner == module { self } else { self.strict() }
    }

    /// Where a property is last given a value, as a module has it, and the module that is in.
    fn value_in(&self, module: Node<'a>, name: &str) -> Option<(Node<'a>, Node<'a>)> {
        self.with_ancestors(module).into_iter().find_map(|owner| {
            let values = self.caches.values.get_or(owner, || {
                let properties = owner
                    .members()
                    .filter(|it| it.is(Kind::ClassProperty) && !it.is_local());
                let values: FxHashMap<_, _> = properties
                    .filter(|it| it.value().is_some())
                    .filter_map(|it| Some((it.name()?, it)))
                    .collect();
                values.into()
            });
            Some((owner, *values.get(name)?))
        })
    }

    /// The module that an access takes a member from, if that is known to be no other.
    fn module_used(&self, access: Node<'a>, member: Node<'a>) -> Option<Node<'a>> {
        let module = match access.kind() {
            Kind::QualifiedAccess => self.module_of(access.expr()?)?,
            Kind::SuperAccess => return None,
            _ => {
                let module = access.module();
                // In an object, what is not written around it is the object's.
                let is_of_object = member.module() != module
                    && access.enclosing(|kind| kind == Kind::ObjectBody).is_some();
                (!is_of_object).then_some(module)?
            }
        };
        let members = self.members(module);
        let named = if member.kind().is_method() {
            &members.methods
        } else {
            &members.properties
        };
        let is_there = member.module() == module || named.get(member.name()?) == Some(&member);
        is_there.then_some(module)
    }

    /// The module that an expression is, if it is an unchanged one.
    fn module_of(&self, expr: Node<'a>) -> Option<Node<'a>> {
        self.caches
            .modules
            .get_or(expr, || self.compute_module_of(expr))
    }

    fn compute_module_of(&self, expr: Node<'a>) -> Option<Node<'a>> {
        match expr.kind() {
            Kind::ImportExpr => self.import_target(expr),
            Kind::ModuleExpr => self.shown.map(|_| expr.module()),
            Kind::ParenthesizedExpr => self.module_of(expr.expr()?),
            Kind::UnqualifiedAccess | Kind::QualifiedAccess if expr.is_property_access() => {
                let property = self.access(expr)?.0.node()?;
                if property.is(Kind::Import) {
                    return self.import_target(property);
                }
                // Modules can be made from each other.
                self.once(expr, Task::Module, || {
                    if property.is_local() {
                        return self.module_of(property.value()?);
                    }
                    if !self.is_late_bound(property) {
                        return None;
                    }
                    let module = self.module_used(expr, property)?;
                    let (owner, property) = self.value_in(module, property.name()?)?;
                    self.reading(module, owner).module_of(property.value()?)
                })?
            }
            _ => None,
        }
    }
}
