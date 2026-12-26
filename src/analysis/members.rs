//! What classes and modules have, their own and what they inherit.

use std::{hash::BuildHasherDefault, rc::Rc};

use indexmap::IndexMap;
use rustc_hash::FxHasher;

use super::{Analysis, Task};
use crate::syntax::{Kind, Node};

/// Definitions by name, in the order they are inherited and written.
pub type Named<'a> = IndexMap<&'a str, Node<'a>, BuildHasherDefault<FxHasher>>;

/// The members of a class or module that are not local.
#[derive(Clone, Debug, Default)]
pub struct Members<'a> {
    pub methods: Named<'a>,
    /// Each property where it is defined, which is where it was last given a type.
    pub properties: Named<'a>,
    /// Each property where it was last mentioned.
    pub latest_properties: Named<'a>,
    /// A module's classes and type aliases.
    pub types: Named<'a>,
    /// Both of a module's `types` and `properties`, which share their names.
    pub types_and_properties: Named<'a>,
}

impl<'a> Members<'a> {
    fn add(&mut self, member: Node<'a>) {
        let Some(name) = member.name().filter(|_| !member.is_local()) else {
            return;
        };
        match member.kind() {
            Kind::ClassMethod => {
                self.methods.insert(name, member);
            }
            Kind::ClassProperty => {
                // Without a type it is what the inherited one is, with another value.
                if member.declared_type().is_some() || !self.properties.contains_key(name) {
                    self.properties.insert(name, member);
                    self.types_and_properties.insert(name, member);
                }
                self.latest_properties.insert(name, member);
            }
            kind if kind.is_type_def() => {
                self.types.insert(name, member);
                self.types_and_properties.insert(name, member);
            }
            _ => {}
        }
    }
}

impl<'a> Analysis<'a> {
    /// The members of a class or module, with those it inherits.
    pub fn members(&self, owner: Node<'a>) -> Rc<Members<'a>> {
        self.caches.members.get_or(owner, || {
            // What inherits from itself has no more than its own.
            let inherited = self.once(owner, Task::Members, || {
                let parent = self.parent(owner).or_else(|| {
                    // Every module's class extends `Module`.
                    owner.is(Kind::Module).then_some(self.base.module_class)
                })?;
                Some(self.members(parent))
            });
            let inherited = inherited.flatten();
            // What amends another module adds only local members to it.
            if let Some(inherited) = inherited.as_ref().filter(|_| owner.is_amends()) {
                return inherited.clone();
            }
            let mut members = inherited.as_deref().cloned().unwrap_or_default();
            owner.members().for_each(|member| members.add(member));
            members.into()
        })
    }

    /// What a class or module directly inherits from: a class, or a module.
    pub fn parent(&self, owner: Node<'a>) -> Option<Node<'a>> {
        if owner.is(Kind::Module) {
            return self.supermodule(owner);
        }
        self.caches.superclasses.get_or(owner, || {
            let Some(extends) = owner.superclass_type() else {
                let is_root = owner == self.base.any || owner == self.base.typed;
                return (!is_root).then_some(self.base.typed);
            };
            match extends.kind() {
                Kind::ModuleType => Some(owner.module()),
                Kind::DeclaredType => {
                    let mut parent = self.type_definition(extends)?;
                    while parent.is(Kind::TypeAlias) && !self.is_recursive(parent) {
                        parent = self.type_definition(parent.declared_type()?)?;
                    }
                    matches!(parent.kind(), Kind::Class | Kind::Module).then_some(parent)
                }
                _ => None,
            }
        })
    }

    /// A class or module and all it inherits from, nearest first.
    ///
    /// The class of the topmost module extends `Module`, and any other that is written is `Typed`.
    pub fn with_ancestors(&self, owner: Node<'a>) -> Vec<Node<'a>> {
        let mut ancestors = vec![owner];
        loop {
            let last = ancestors[ancestors.len() - 1];
            let parent = self.parent(last).or_else(|| {
                if last.is(Kind::Module) {
                    Some(self.base.module_class)
                } else {
                    last.superclass_type().map(|_| self.base.typed)
                }
            });
            match parent {
                Some(parent) if !ancestors.contains(&parent) => ancestors.push(parent),
                _ => return ancestors,
            }
        }
    }

    /// Whether a class is another, or inherits from it.
    pub fn is_subclass(&self, class: Node<'a>, other: Node<'a>) -> bool {
        class == other || self.with_ancestors(class).contains(&other)
    }

    /// Whether a class or module inherits from something that was not found, or not yet.
    pub fn inherits_unknown(&self, definition: Node<'a>) -> bool {
        let names_parent = |it: Node<'a>| match it.kind() {
            Kind::Module => it.extends_or_amends().is_some(),
            _ => it.superclass_type().is_some(),
        };
        self.with_ancestors(definition)
            .into_iter()
            .any(|it| self.parent(it).is_none() && names_parent(it))
    }

    /// Whether a class inherits from a module's class.
    pub(super) fn extends_module(&self, class: Node<'a>, module: Node<'a>) -> bool {
        module.is_abstract_or_open() && self.with_ancestors(class).contains(&module)
    }

    /// Whether a property is given a type, or first mentioned, where it is written.
    pub fn is_definition(&self, property: Node<'a>) -> bool {
        if property.declared_type().is_some() || property.is_local() {
            return true;
        }
        if property.is(Kind::ObjectProperty) {
            return false;
        }
        let (Some(owner), Some(name)) = (property.owner(), property.name()) else {
            return false;
        };
        if owner.is_amends() {
            return false;
        }
        let inherited = self
            .parent(owner)
            .or(owner.is(Kind::Module).then_some(self.base.module_class));
        !inherited.is_some_and(|parent| self.members(parent).properties.contains_key(name))
    }

    /// What a class or module inherits that has to be defined but is not, methods first.
    pub fn unimplemented(&self, definition: Node<'a>) -> Vec<Node<'a>> {
        let Some(parent) = self.parent(definition) else {
            return Vec::new();
        };
        let inherited = self.members(parent);
        let methods = inherited.methods.values().filter(|it| it.is_abstract());
        let properties = inherited.latest_properties.values().filter(|property| {
            property.is_fixed_or_const()
                && property.value().is_none()
                && property.object_body().is_none()
                && !self.has_default(property.declared_type())
        });
        let is_defined = |member: &Node<'a>| {
            definition.members().any(|own| {
                own.name() == member.name() && own.kind().is_method() == member.kind().is_method()
            })
        };
        methods
            .chain(properties)
            .copied()
            .filter(|member| !is_defined(member))
            .collect()
    }

    /// Whether the type of a method's body may not be that of an overriding one's.
    pub fn is_overridable(&self, method: Node<'a>) -> bool {
        if method.is_local() || method.is(Kind::ObjectMethod) {
            return false;
        }
        method.is_abstract() || method.owner().is_some_and(Node::is_abstract_or_open)
    }
}
