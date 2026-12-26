//! The type of what a name stands for, given what is known where it is used.

use std::ops::ControlFlow;

use super::{Analysis, Bindings, Element, Lookup, Step, Substitution, Type, TypeKind, Value};
use crate::syntax::{Kind, Node};

/// Finds the type of the first thing with some name.
#[derive(Clone)]
pub(super) struct Query<'q, 'a> {
    analysis: &'q Analysis<'a>,
    name: &'q str,
    /// The access the name is in, whose arguments tell what a method's result is.
    access: Option<Node<'a>>,
    /// What is bound where the access is, which its arguments go by.
    pub caller: Bindings<'a>,
    receiver: Type<'a>,
    pub keeps_variables: bool,
    is_non_null: bool,
    excluded: Vec<Type<'a>>,
    /// What the nearest test that holds says it is.
    tested: Option<Type<'a>>,
    result: Option<Type<'a>>,
}

impl<'a> Analysis<'a> {
    pub(super) fn query<'q>(
        &'q self,
        name: &'q str,
        access: Option<Node<'a>>,
        receiver: Type<'a>,
    ) -> Query<'q, 'a> {
        Query {
            analysis: self,
            name,
            access,
            caller: Bindings::default(),
            receiver,
            keeps_variables: false,
            is_non_null: false,
            excluded: Vec::new(),
            tested: None,
            result: None,
        }
    }

    /// The type of a member of a value of some type, which is unknown if there is none.
    pub(super) fn member_type(
        &self,
        ty: &Type<'a>,
        is_property: bool,
        query: Query<'_, 'a>,
    ) -> Type<'a> {
        self.found_member_type(ty, is_property, &query)
            .unwrap_or(Type::UNKNOWN)
    }

    fn found_member_type(
        &self,
        ty: &Type<'a>,
        is_property: bool,
        query: &Query<'_, 'a>,
    ) -> Option<Type<'a>> {
        let ty = self.unaliased(ty);
        // Each alternative can have its own member of the name.
        if let TypeKind::Union(sides) = &ty.kind
            && !ty.is_literals()
        {
            let left = self.found_member_type(&sides.0, is_property, query);
            let right = self.found_member_type(&sides.1, is_property, query);
            return match (left, right) {
                (Some(left), Some(right)) if left.is_unknown() || right.is_unknown() => {
                    Some(Type::UNKNOWN)
                }
                (Some(left), Some(right)) => Some(self.union(left, right)),
                (left, right) => left.or(right),
            };
        }
        let mut query = query.clone();
        let lookup = Lookup::named(query.name, is_property);
        let _ = self.each_member(&ty, &lookup, &mut |step| query.step(step));
        query.found()
    }
}

impl<'a> Query<'_, 'a> {
    pub fn found(self) -> Option<Type<'a>> {
        let tested = || Some(self.narrowed(self.tested.clone()?));
        self.result.clone().or_else(tested)
    }

    /// What a value of type `ty` is known to be, once every fact about it was taken in.
    pub fn narrow(&self, ty: Type<'a>) -> Type<'a> {
        let analysis = self.analysis;
        let ty = match &self.tested {
            Some(tested) if !tested.is_unknown() && !analysis.is_always(&ty, tested) => {
                // A test for something wider, such as `NonNull`, only adds its conditions.
                if ty.has_unknown() || !analysis.is_subtype(&ty, tested) {
                    tested.clone()
                } else if [tested, &analysis.unaliased(tested)]
                    .into_iter()
                    .any(|it| analysis.failed_condition(it, Some(&Value::Null)).is_some())
                {
                    analysis.non_null(&ty)
                } else {
                    ty
                }
            }
            _ => ty,
        };
        self.narrowed(ty)
    }

    /// Takes in one thing found on the way out from where the name is.
    pub fn step(&mut self, step: Step<'_, 'a>) -> ControlFlow<()> {
        let ty = match step {
            Step::NotNull { name } if name == self.name => {
                self.is_non_null = true;
                return ControlFlow::Continue(());
            }
            Step::TypeTest {
                name,
                ty,
                bindings,
                holds,
            } if name == self.name => {
                let ty = self
                    .analysis
                    .type_of(Some(ty), &self.substitution(bindings));
                if !holds {
                    self.excluded.push(ty);
                } else if self.tested.is_none() {
                    self.tested = Some(ty);
                }
                return ControlFlow::Continue(());
            }
            Step::Element {
                name,
                element,
                bindings,
                ..
            } if name == self.name => self.type_of_element(&element, bindings),
            _ => return ControlFlow::Continue(()),
        };
        self.result = Some(self.narrow(ty));
        ControlFlow::Break(())
    }

    fn substitution(&self, bindings: &Bindings<'a>) -> Substitution<'a> {
        Substitution {
            bindings: bindings.clone(),
            keeps_variables: self.keeps_variables,
            this: Some(self.analysis.this_in_call(self.access, &self.receiver)),
        }
    }

    /// The type with what is known about it here.
    fn narrowed(&self, ty: Type<'a>) -> Type<'a> {
        let ty = self.without_excluded(&ty);
        if self.access.is_some_and(Node::is_null_safe) {
            self.analysis.nullable(ty)
        } else if self.is_non_null {
            self.analysis.non_null(&ty)
        } else {
            ty
        }
    }

    fn without_excluded(&self, ty: &Type<'a>) -> Type<'a> {
        let sides = match &ty.kind {
            _ if self.excluded.is_empty() => return ty.clone(),
            TypeKind::Alias(..) => {
                return self
                    .analysis
                    .keep_alias(ty, |aliased| self.without_excluded(aliased));
            }
            TypeKind::Union(sides) => sides,
            _ => return ty.clone(),
        };
        let is_excluded = |side: &Type<'a>| {
            self.excluded
                .iter()
                .any(|it| self.analysis.is_always(side, it))
        };
        match (is_excluded(&sides.0), is_excluded(&sides.1)) {
            (true, true) => Type::NOTHING,
            (true, false) => self.without_excluded(&sides.1),
            (false, true) => self.without_excluded(&sides.0),
            (false, false) => {
                let narrowed = (
                    self.without_excluded(&sides.0),
                    self.without_excluded(&sides.1),
                );
                if narrowed == **sides {
                    ty.clone()
                } else {
                    self.analysis.union(narrowed.0, narrowed.1)
                }
            }
        }
    }

    fn type_of_element(&self, element: &Element<'a>, bindings: &Bindings<'a>) -> Type<'a> {
        let node = match element {
            Element::Node(node) => *node,
            Element::Referenced(referenced) => return referenced.ty.clone(),
        };
        let base = &self.analysis.base;
        match node.kind() {
            Kind::Import => self
                .analysis
                .import_type(node, &self.substitution(bindings)),
            Kind::Class => Type::generic(base.class, vec![Type::class(node)]),
            Kind::TypeAlias => {
                let alias = self
                    .analysis
                    .definition_type(node, &Substitution::default());
                Type::generic(base.type_alias, vec![alias])
            }
            kind if kind.is_method() => self.result_type(node, bindings),
            kind if kind.is_property()
                && self.analysis.presumes
                && node.declared_type().is_none() =>
            {
                self.analysis
                    .definition_type(self.latest(node), &self.substitution(bindings))
            }
            _ => self
                .analysis
                .definition_type(node, &self.substitution(bindings)),
        }
    }

    /// Where a property without a type was last given a value, as seen from the access.
    fn latest(&self, property: Node<'a>) -> Node<'a> {
        let receiver = self.analysis.to_class(&self.receiver);
        let receiver = receiver.and_then(|ty| match ty.kind {
            TypeKind::Class(class, _) => Some(class),
            TypeKind::Module(module, _) => Some(module),
            _ => None,
        });
        // What amends a module has the type of that module, so its own values are found by name.
        let imported = self
            .access
            .filter(|access| access.is(Kind::QualifiedAccess))
            .and_then(Node::expr)
            .and_then(|before| match before.kind() {
                Kind::ImportExpr => self.analysis.import_target(before),
                kind if kind.is_access() => self.analysis.access_target(before)?.node(),
                _ => None,
            });
        let module = self.access.map(Node::module);
        let is_same = |owner: &Node<'a>| {
            let members = self.analysis.members(*owner);
            members.properties.get(self.name) == Some(&property)
        };
        let owner = [imported, receiver, module]
            .into_iter()
            .flatten()
            .find(is_same);
        let Some(owner) = owner else {
            return property;
        };
        // The members of what amends a module are those of that module.
        if !owner.is_amends()
            && let Some(latest) = self
                .analysis
                .members(owner)
                .latest_properties
                .get(self.name)
            && latest.value().is_some()
        {
            return *latest;
        }
        let ancestors = self.analysis.with_ancestors(owner);
        ancestors
            .into_iter()
            .flat_map(Node::members)
            .find(|member| {
                member.kind().is_property()
                    && !member.is_local()
                    && member.name() == Some(self.name)
                    && member.value().is_some()
            })
            .unwrap_or(property)
    }

    /// The type of what a method returns when it is called as in the access.
    fn result_type(&self, method: Node<'a>, bindings: &Bindings<'a>) -> Type<'a> {
        let base = &self.analysis.base;
        let arguments = || self.access.into_iter().flat_map(Node::arguments);
        let type_of = |expr| self.analysis.expr_type_with(Some(expr), &self.caller);
        // What these two return depends on more than their signatures say.
        if method == base.map_constructor {
            if arguments().count() < 2 {
                return Type::class(base.map);
            }
            let every_second = |first| {
                self.analysis
                    .union_of(arguments().skip(first).step_by(2).map(type_of))
            };
            return Type::generic(base.map, vec![every_second(0), every_second(1)]);
        }
        if method == base.get_class {
            let class = self.analysis.to_class(&self.receiver);
            return Type::generic(
                base.class,
                vec![class.unwrap_or_else(|| self.receiver.clone())],
            );
        }
        let bindings = if method.type_parameters().next().is_none() {
            bindings.clone()
        } else if self
            .access
            .is_some_and(|access| access.type_argument_list().is_some())
        {
            self.analysis
                .with_type_arguments(bindings, self.access, method)
        } else {
            let substitution = Substitution {
                keeps_variables: true,
                ..self.substitution(bindings)
            };
            let arguments: Vec<_> = arguments().map(type_of).collect();
            let mut inferred = Vec::new();
            for (index, parameter) in method.parameters().enumerate().take(arguments.len()) {
                let declared = self
                    .analysis
                    .type_of(parameter.declared_type(), &substitution);
                self.infer(&declared, &arguments[index..], &mut inferred);
            }
            bindings.with(inferred)
        };
        self.analysis
            .definition_type(method, &self.substitution(&bindings))
    }

    /// Works out type parameters from what is passed for a parameter, which is
    /// the first of `given` or, if it takes any number, all of them.
    fn infer(
        &self,
        declared: &Type<'a>,
        given: &[Type<'a>],
        inferred: &mut Vec<(Node<'a>, Type<'a>)>,
    ) {
        let Some(first) = given.first() else { return };
        match &declared.kind {
            TypeKind::Variable(parameter) => inferred.push((*parameter, first.clone())),
            TypeKind::Class(class, _) if *class == self.analysis.base.var_args => {
                let all = self.analysis.union_of(given.iter().cloned());
                self.infer(&declared.argument(0), &[all], inferred);
            }
            TypeKind::Class(..) => {
                let Some(first) = self.analysis.to_class(first) else {
                    return;
                };
                for (declared, given) in declared.arguments().iter().zip(first.arguments()) {
                    self.infer(declared, std::slice::from_ref(given), inferred);
                }
            }
            TypeKind::Alias(..) => self.analysis.through_alias(declared, (), |declared| {
                self.infer(declared, given, inferred)
            }),
            _ => {}
        }
    }
}

impl<'a> Analysis<'a> {
    /// Adds the type arguments that an access gives a method, as in `foo<Bar>()`.
    pub(super) fn with_type_arguments(
        &self,
        bindings: &Bindings<'a>,
        access: Option<Node<'a>>,
        method: Node<'a>,
    ) -> Bindings<'a> {
        let substitution = Substitution {
            bindings: bindings.clone(),
            keeps_variables: true,
            this: None,
        };
        let given = access
            .into_iter()
            .flat_map(Node::type_arguments)
            .map(|argument| self.type_of(Some(argument), &substitution));
        bindings.with(method.type_parameters().zip(given))
    }
}
