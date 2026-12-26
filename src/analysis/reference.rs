//! `pkl.ref#Reference`, whose members are those of what it refers to.

use std::{ops::ControlFlow, rc::Rc};

use super::{Analysis, Substitution, Type, TypeKind};
use crate::syntax::{Kind, Node};

/// A property of a `Reference`, which there is no declaration of.
#[derive(Clone, Debug)]
pub struct Referenced<'a> {
    pub name: Rc<str>,
    /// The type of the property: another `Reference`.
    pub ty: Type<'a>,
    /// The properties of the name in what the reference can refer to.
    pub properties: Vec<Node<'a>>,
}

impl<'a> Analysis<'a> {
    pub(super) fn reference_class(&self) -> Option<Node<'a>> {
        *self.caches.reference_class.get_or_init(|| {
            let module = self
                .workspace
                .module(&self.workspace.stdlib("ref"))?
                .module();
            module
                .children_of(|kind| kind == Kind::Class)
                .find(|class| class.name() == Some("Reference"))
        })
    }

    pub(super) fn is_reference(&self, class: Node<'a>) -> bool {
        // The name comes first to not load the module for every class there is.
        class.name() == Some("Reference") && self.reference_class() == Some(class)
    }

    /// Goes through the properties that a reference has.
    pub(super) fn each_referenced(
        &self,
        reference: &Type<'a>,
        wanted: Option<&str>,
        visit: &mut dyn FnMut(Rc<Referenced<'a>>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let mut offer = |name: &str| match self.referenced(reference, name) {
            Some(referenced) => visit(Rc::new(referenced)),
            None => ControlFlow::Continue(()),
        };
        if let Some(name) = wanted {
            return offer(name);
        }
        // Every alternative has to have a property, so those of one are enough.
        let candidates = self.referents(&reference.argument(1));
        let first = candidates
            .iter()
            .find(|candidate| !candidate.is(self.base.null));
        let Some(TypeKind::Class(owner, _) | TypeKind::Module(owner, _)) = first.map(|it| &it.kind)
        else {
            return ControlFlow::Continue(());
        };
        self.members(*owner)
            .properties
            .keys()
            .try_for_each(|name| offer(name))
    }

    /// The property of some name, if everything the reference can refer to has one.
    fn referenced(&self, reference: &Type<'a>, name: &str) -> Option<Referenced<'a>> {
        let referent = reference.argument(1);
        let mut types = Vec::new();
        let mut properties = Vec::new();
        if referent.is_unknown() {
            types.push(Type::UNKNOWN);
        }
        for candidate in self.referents(&referent) {
            // Nothing is known of either's properties, and null's are null.
            if candidate.is(self.base.null) {
                types.push(candidate);
            } else if candidate.is(self.base.dynamic) && name != "default" {
                types.push(Type::UNKNOWN);
            } else {
                let property = self.referable_property(&candidate, name)?;
                let substitution = Substitution::of(candidate.bindings());
                types.push(self.type_of(property.declared_type(), &substitution));
                properties.push(property);
            }
        }
        let ty = self.reference_to(reference, types)?;
        Some(Referenced {
            name: name.into(),
            ty,
            properties,
        })
    }

    /// A property that Pkl lets a reference go through.
    fn referable_property(&self, owner: &Type<'a>, name: &str) -> Option<Node<'a>> {
        let (TypeKind::Class(definition, _) | TypeKind::Module(definition, _)) = owner.kind else {
            return None;
        };
        let property = *self.members(definition).properties.get(name)?;
        let is_output =
            name == "output" && self.is_subtype(owner, &Type::class(self.base.module_class));
        let is_external = property.is_external()
            || property
                .owner()
                .is_some_and(|owner| owner.is(Kind::Class) && owner.is_external());
        // These are not external but cannot be gone through either.
        let is_in_object = [self.base.listing, self.base.mapping, self.base.dynamic]
            .into_iter()
            .any(|class| owner.is(class));
        (!is_output && !is_external && !is_in_object).then_some(property)
    }

    /// What a reference can refer to, one by one.
    fn referents(&self, referent: &Type<'a>) -> Vec<Type<'a>> {
        let ty = self.unaliased(referent);
        match &ty.kind {
            TypeKind::Class(..) | TypeKind::Module(..) => vec![ty],
            TypeKind::Union(sides) => {
                let mut referents = self.referents(&sides.0);
                referents.extend(self.referents(&sides.1));
                referents
            }
            _ => Vec::new(),
        }
    }

    /// A reference in the same domain, to any of some types.
    fn reference_to(&self, reference: &Type<'a>, types: Vec<Type<'a>>) -> Option<Type<'a>> {
        let referent = if types.iter().any(Type::is_unknown) {
            Type::UNKNOWN
        } else {
            types.into_iter().reduce(|a, b| self.union(a, b))?
        };
        Some(Type::generic(
            self.reference_class()?,
            vec![reference.argument(0), referent],
        ))
    }

    /// The type of `x[key]` where `x` is a reference.
    pub(super) fn subscripted_reference(&self, reference: &Type<'a>, key: &Type<'a>) -> Type<'a> {
        let base = &self.base;
        let referent = reference.argument(1);
        if referent.is_unknown() {
            return reference.clone();
        }
        let mut types = Vec::new();
        for candidate in self.referents(&referent) {
            let (first, last) = (candidate.argument(0), candidate.argument(1));
            if candidate.is(base.null) {
                types.push(candidate);
            } else if candidate.is(base.dynamic) {
                types.push(Type::UNKNOWN);
            } else if (candidate.is(base.listing) || candidate.is(base.list))
                && self.is_subtype(key, &Type::class(base.int))
            {
                types.push(first);
            } else if (candidate.is(base.mapping) || candidate.is(base.map))
                && self.is_subtype(key, &first)
            {
                types.push(last);
            } else {
                return Type::NOTHING;
            }
        }
        self.reference_to(reference, types).unwrap_or(Type::NOTHING)
    }

    /// The type that `y` has to have in `x[y]` where `x` is a reference.
    pub(super) fn reference_key_type(&self, reference: &Type<'a>) -> Type<'a> {
        let base = &self.base;
        let candidates = self.referents(&reference.argument(1));
        let is_any = |classes: &[Node<'a>]| {
            candidates
                .iter()
                .any(|candidate| classes.iter().any(|class| candidate.is(*class)))
        };
        if reference.argument(1).is_unknown() || is_any(&[base.dynamic]) {
            return Type::UNKNOWN;
        }
        let keys = candidates.iter().filter_map(|candidate| {
            if candidate.is(base.listing) || candidate.is(base.list) {
                Some(Type::class(base.int))
            } else if candidate.is(base.mapping) || candidate.is(base.map) {
                Some(candidate.argument(0))
            } else {
                None
            }
        });
        let otherwise = if is_any(&[base.null]) {
            Type::UNKNOWN
        } else {
            Type::NOTHING
        };
        keys.reduce(|a, b| self.union(a, b)).unwrap_or(otherwise)
    }
}
