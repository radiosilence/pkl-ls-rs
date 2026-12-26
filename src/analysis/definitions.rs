//! The types of definitions, and those that are written out.

use super::{Analysis, Bindings, Element, Task, Type, TypeKind, Value, scope::is_generator_body};
use crate::syntax::{Kind, Node};

/// What to put in for parts of a type as it is written.
#[derive(Clone, Debug, Default)]
pub struct Substitution<'a> {
    pub bindings: Bindings<'a>,
    /// Leaves type parameters that nothing is bound to as they are, rather than unknown.
    pub keeps_variables: bool,
    /// What `this` is, if not the type of `this` where the type is written.
    pub this: Option<Type<'a>>,
}

impl<'a> Substitution<'a> {
    pub fn of(bindings: Bindings<'a>) -> Self {
        Self {
            bindings,
            ..Self::default()
        }
    }

    fn is_empty(&self) -> bool {
        self.is_only_this() && self.this.is_none()
    }

    fn is_only_this(&self) -> bool {
        self.bindings.is_empty() && !self.keeps_variables
    }
}

impl<'a> Analysis<'a> {
    /// The type that is written, which is unknown if there is none.
    pub fn type_of(&self, written: Option<Node<'a>>, substitution: &Substitution<'a>) -> Type<'a> {
        let Some(written) = written else {
            return Type::UNKNOWN;
        };
        let names_this = || written.subtree().any(|node| node.is(Kind::ThisType));
        if substitution.is_empty() || (substitution.is_only_this() && !names_this()) {
            return self.caches.types.get_or(written, || {
                self.compute_type_of(written, &Substitution::default())
            });
        }
        self.compute_type_of(written, substitution)
    }

    /// The type that is written, with nothing put in for type parameters.
    pub fn written_type(&self, written: Option<Node<'a>>) -> Type<'a> {
        self.type_of(written, &Substitution::default())
    }

    fn compute_type_of(&self, written: Node<'a>, substitution: &Substitution<'a>) -> Type<'a> {
        let part = |part| self.type_of(part, substitution);
        match written.kind() {
            Kind::DeclaredType => self.declared_type(written, substitution),
            Kind::ParenthesizedType | Kind::DefaultUnionType => part(written.type_child()),
            Kind::NullableType => self.nullable(part(written.type_child())),
            Kind::UnionType => self.union_of(written.types().map(|ty| part(Some(ty)))),
            Kind::ConstrainedType => {
                let ty = part(written.type_child()).with_constraint(Some(written));
                // `List.mapNonNull()` returns a `List<Result(this != null)>`.
                // The condition may name the type it is part of.
                let refuses_null = || {
                    self.once(written, Task::Condition, || {
                        self.failed_condition(&ty, Some(&Value::Null)).is_some()
                    })
                };
                if self.is_nullable(&ty) && refuses_null() == Some(true) {
                    self.non_null(&ty).with_constraint(Some(written))
                } else {
                    ty
                }
            }
            // The parameters come first, and then the result.
            Kind::FunctionType => {
                self.function_type(written.types().map(|ty| part(Some(ty))).collect())
            }
            Kind::NothingType => Type::NOTHING,
            Kind::ModuleType => self.module_type(written.module(), "module"),
            Kind::ThisType => substitution
                .this
                .clone()
                .unwrap_or_else(|| self.this_type(written, &substitution.bindings)),
            Kind::StringLiteralType => written
                .child_of(Kind::StringConstant)
                .and_then(Node::string_value)
                .map_or(Type::UNKNOWN, Type::literal),
            _ => Type::UNKNOWN,
        }
    }

    fn declared_type(&self, written: Node<'a>, substitution: &Substitution<'a>) -> Type<'a> {
        let Some(definition) = self.type_definition(written) else {
            return Type::UNKNOWN;
        };
        let arguments = || {
            written
                .type_arguments()
                .map(|argument| self.type_of(Some(argument), substitution))
                .collect()
        };
        match definition.kind() {
            Kind::Module => self.module_type(definition, written.name().unwrap_or("module")),
            Kind::Class => Type::generic(definition, arguments()),
            Kind::TypeAlias => self.alias_type(definition, arguments()),
            // Nothing else is found but a type parameter.
            _ => match substitution.bindings.get(definition) {
                Some(bound) => bound.clone(),
                None if substitution.keeps_variables => TypeKind::Variable(definition).into(),
                None => Type::UNKNOWN,
            },
        }
    }

    fn alias_type(&self, alias: Node<'a>, arguments: Vec<Type<'a>>) -> Type<'a> {
        if self.is_recursive(alias) {
            Type::UNKNOWN
        } else {
            Type::alias(alias, arguments)
        }
    }

    /// A module's type is that of the module it is an object of the class of.
    pub fn module_type(&self, module: Node<'a>, name: &'a str) -> Type<'a> {
        TypeKind::Module(self.module_class_owner(module), name).into()
    }

    /// The type of functions with some parameters and, last, a result.
    pub(super) fn function_type(&self, signature: Vec<Type<'a>>) -> Type<'a> {
        let parameters = signature.len().saturating_sub(1);
        match self.base.function_class(parameters) {
            Some(class) => Type::generic(class, signature),
            // There are no functions with so many. Only the result is of use.
            None => Type::generic(
                self.base.function,
                signature.into_iter().next_back().into_iter().collect(),
            ),
        }
    }

    /// The type of what a definition, or a member of an object, stands for.
    pub fn definition_type(&self, node: Node<'a>, substitution: &Substitution<'a>) -> Type<'a> {
        let compute = || {
            self.once(node, Task::Definition, || {
                self.compute_definition_type(node, substitution, true)
            })
            .unwrap_or(Type::UNKNOWN)
        };
        if substitution.is_empty() {
            return self.caches.definitions.get_or(node, compute);
        }
        compute()
    }

    /// The type a value has to have, which does not depend on the value there is.
    pub fn expected_member_type(&self, node: Node<'a>, bindings: &Bindings<'a>) -> Type<'a> {
        let substitution = Substitution::of(bindings.clone());
        self.once(node, Task::Expected, || {
            self.compute_definition_type(node, &substitution, false)
        })
        .unwrap_or(Type::UNKNOWN)
    }

    /// `infers` lets the type come from an expression where none is written.
    fn compute_definition_type(
        &self,
        node: Node<'a>,
        substitution: &Substitution<'a>,
        infers: bool,
    ) -> Type<'a> {
        let bindings = &substitution.bindings;
        match node.kind() {
            Kind::Module => self.module_type(node, self.file(node).short_name()),
            Kind::Class => Type::class(node),
            Kind::TypeAlias => self.alias_type(node, Vec::new()),
            kind if kind.is_method() => match node.declared_type() {
                Some(result) => self.type_of(Some(result), substitution),
                None if infers && (self.presumes || !self.is_overridable(node)) => {
                    self.expr_type_with(node.value(), bindings)
                }
                None => Type::UNKNOWN,
            },
            kind if kind.is_property() => self.property_type(node, substitution, infers),
            Kind::ObjectEntry | Kind::ObjectElement => {
                let this = self.this_type(node, bindings);
                self.to_class(&this)
                    .map_or(Type::UNKNOWN, |object| self.element_type(&object))
            }
            Kind::MemberPredicate => self.predicate_type(node, bindings),
            Kind::Parameter => match node.declared_type() {
                Some(written) => self.type_of(Some(written), substitution),
                None => self.parameter_type(node, bindings),
            },
            _ => Type::UNKNOWN,
        }
    }

    fn property_type(
        &self,
        property: Node<'a>,
        substitution: &Substitution<'a>,
        infers: bool,
    ) -> Type<'a> {
        if let Some(written) = property.declared_type() {
            return self.type_of(Some(written), substitution);
        }
        if infers
            && (property.is_local() || property.is_fixed_or_const())
            && let Some(value) = property.value()
        {
            return self.expr_type_with(Some(value), &substitution.bindings);
        }
        let presumed = || {
            let value = property.value().filter(|_| infers && self.presumes);
            self.expr_type_with(value, &substitution.bindings)
        };
        let Some(name) = property.name().filter(|_| !self.is_definition(property)) else {
            return presumed();
        };
        // It has the type of the property it overrides.
        let this = self.this_type(property, &substitution.bindings);
        let is_untyped = || match self.find_member(&this, name, true) {
            Some(Element::Node(overridden)) => overridden.declared_type().is_none(),
            Some(Element::Referenced(_)) => false,
            None => true,
        };
        if infers && self.presumes && is_untyped() {
            return presumed();
        }
        let mut query = self.query(name, None, this.clone());
        query.keeps_variables = substitution.keeps_variables;
        self.member_type(&this, true, query)
    }

    /// The type of a listing's elements or a mapping's values.
    pub(super) fn element_type(&self, object: &Type<'a>) -> Type<'a> {
        if object.is(self.base.listing) {
            object.argument(0)
        } else if object.is(self.base.mapping) {
            object.argument(1)
        } else {
            Type::UNKNOWN
        }
    }

    /// The type of the members that `[[…]]` selects, which `[[this is Foo]]` narrows.
    fn predicate_type(&self, predicate: Node<'a>, bindings: &Bindings<'a>) -> Type<'a> {
        let this = self.this_type(predicate, bindings);
        let Some(object) = self.to_class(&this) else {
            return Type::UNKNOWN;
        };
        let element = self.element_type(&object);
        let Some(condition) = predicate.key() else {
            return element;
        };
        let mut query = self.query("this", None, object);
        let _ = self.each_fact(condition, true, bindings, &mut |step| query.step(step));
        query.narrow(element)
    }

    /// The type of a parameter that is not given one where it is written.
    fn parameter_type(&self, parameter: Node<'a>, bindings: &Bindings<'a>) -> Type<'a> {
        let Some(owner) = parameter.parent() else {
            return Type::UNKNOWN;
        };
        match owner.kind() {
            Kind::LetExpr => self.expr_type_with(owner.expr(), bindings),
            Kind::ForGenerator => {
                let mut parameters = owner.parameters();
                let is_key = parameters.next() == Some(parameter) && parameters.next().is_some();
                let iterable = self.expr_type_with(owner.expr(), bindings);
                self.to_class(&iterable).map_or(Type::UNKNOWN, |iterable| {
                    self.iterated_type(&iterable, is_key)
                })
            }
            Kind::ParameterList => {
                let Some(function) = owner.parent() else {
                    return Type::UNKNOWN;
                };
                let ty = match function.kind() {
                    Kind::FunctionExpr => self.expected_type(function, bindings),
                    Kind::ObjectBody => match function.parent() {
                        Some(owner) if owner.is_expr() => {
                            self.expr_type_with(Some(owner), bindings)
                        }
                        Some(owner) => self.expected_member_type(owner, bindings),
                        None => Type::UNKNOWN,
                    },
                    _ => Type::UNKNOWN,
                };
                let ty = self.unaliased(&ty);
                let index = owner.parameters().position(|own| own == parameter);
                match (&ty.kind, index) {
                    // The last argument is the function's result.
                    (TypeKind::Class(class, arguments), Some(index))
                        if self.is_function(*class) && index + 1 < arguments.len() =>
                    {
                        arguments[index].clone()
                    }
                    _ => Type::UNKNOWN,
                }
            }
            _ => Type::UNKNOWN,
        }
    }

    /// The type of the keys, or the values, that a `for` goes through.
    fn iterated_type(&self, iterable: &Type<'a>, is_key: bool) -> Type<'a> {
        let base = &self.base;
        let is_any = |classes: &[Node<'a>]| classes.iter().any(|class| iterable.is(*class));
        if is_any(&[base.map, base.mapping]) {
            iterable.argument(usize::from(!is_key))
        } else if is_any(&[base.list, base.set, base.listing]) {
            if is_key {
                Type::class(base.int)
            } else {
                iterable.argument(0)
            }
        } else if iterable.is(base.int_seq) {
            Type::class(base.int)
        } else if iterable.is(base.bytes) {
            if is_key {
                Type::class(base.int)
            } else {
                self.alias_type(base.uint8, Vec::new())
            }
        } else if is_key && self.is_subtype(iterable, &Type::class(base.typed)) {
            Type::class(base.string)
        } else {
            Type::UNKNOWN
        }
    }

    /// The type of `this` somewhere, with what conditions around an expression say about it.
    pub fn this_type(&self, position: Node<'a>, bindings: &Bindings<'a>) -> Type<'a> {
        let this = self.declared_this_type(position, bindings);
        let mut query = self.query("this", None, this.clone());
        let _ = self.each_fact_of_this(position, bindings, &mut |step| query.step(step));
        query.narrow(this)
    }

    fn declared_this_type(&self, position: Node<'a>, bindings: &Bindings<'a>) -> Type<'a> {
        let mut in_predicate = false;
        let mut in_body = false;
        let mut skips_body = false;
        for node in position.upward() {
            match node.kind() {
                Kind::ObjectBody if skips_body => skips_body = is_generator_body(node),
                Kind::ObjectBody => {
                    in_body = true;
                    if let Some(class) = self.transformed_class(node, bindings) {
                        return class;
                    }
                }
                Kind::AmendExpr | Kind::NewExpr if in_body => {
                    let ty = self.amending(&self.expr_type_with(Some(node), bindings));
                    return self.in_predicate(ty, in_predicate);
                }
                kind if in_body
                    && (kind.is_property()
                        || matches!(
                            kind,
                            Kind::ObjectElement | Kind::ObjectEntry | Kind::MemberPredicate
                        )) =>
                {
                    let substitution = Substitution::of(bindings.clone());
                    let ty = self.amending(&self.definition_type(node, &substitution));
                    return self.in_predicate(ty, in_predicate);
                }
                kind if kind.is_expr() => {
                    if self.is_outside_of_body(node) {
                        skips_body = true;
                    } else if node.parent().is_some_and(|parent| {
                        parent.is(Kind::MemberPredicate) && parent.key() == Some(node)
                    }) {
                        in_predicate = true;
                    }
                }
                Kind::ConstrainedType => {
                    let substitution = Substitution::of(bindings.clone());
                    return self.type_of(node.type_child(), &substitution);
                }
                Kind::Module | Kind::Class | Kind::TypeAlias => {
                    return self.definition_type(node, &Substitution::of(bindings.clone()));
                }
                Kind::Annotation => {
                    return node.type_child().map_or(Type::UNKNOWN, |ty| {
                        let definition = self.type_definition(ty);
                        definition.map_or(Type::UNKNOWN, |definition| {
                            self.definition_type(definition, &Substitution::of(bindings.clone()))
                        })
                    });
                }
                _ => {}
            }
        }
        Type::UNKNOWN
    }

    /// Whether the members of the object an expression is directly in are out of its scope.
    pub(super) fn is_outside_of_body(&self, expr: Node<'a>) -> bool {
        expr.parent().is_some_and(|parent| match parent.kind() {
            Kind::ForGenerator | Kind::WhenGenerator | Kind::ObjectSpread => true,
            Kind::ObjectEntry => parent.key() == Some(expr),
            _ => false,
        })
    }

    fn in_predicate(&self, object: Type<'a>, in_predicate: bool) -> Type<'a> {
        if !in_predicate {
            return object;
        }
        self.to_class(&object)
            .map_or(Type::UNKNOWN, |object| self.element_type(&object))
    }

    /// What `this` is in the entries of a renderer's `convertPropertyTransformers`:
    /// a changed object of the class that is the entry's key.
    fn transformed_class(&self, body: Node<'a>, bindings: &Bindings<'a>) -> Option<Type<'a>> {
        let entry = body
            .parent()
            .filter(|parent| parent.is(Kind::ObjectEntry))?;
        let property = entry.enclosing(Kind::is_property)?;
        if property.name() != Some("convertPropertyTransformers") {
            return None;
        }
        self.renderer_key_class(entry, bindings).map(Type::class)
    }

    /// The class that is an entry's key somewhere in a renderer.
    pub(super) fn renderer_key_class(
        &self,
        entry: Node<'a>,
        bindings: &Bindings<'a>,
    ) -> Option<Node<'a>> {
        let key = entry.key()?;
        let this = self.this_type(key, bindings);
        if !self.is_subtype(&this, &Type::class(self.base.base_value_renderer)) {
            return None;
        }
        let key = Some(key).filter(|key| key.is(Kind::UnqualifiedAccess))?;
        self.access_target(key)?
            .node()
            .filter(|target| target.is(Kind::Class))
    }
}
