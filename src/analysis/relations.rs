//! How types relate, and what can be made of one.

use super::{Analysis, Type, TypeKind, definitions::Substitution};
use crate::syntax::{Kind, Node};

/// How many type aliases are looked through, one in another, before a question is given up.
const MAX_DEPTH: u32 = 24;

/// What to make of what a type leaves open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Doubt {
    /// What is not known fits, and so do conditions.
    Fits,
    /// Like `Fits`, but a class with a constraint only includes itself.
    ConstraintsDiffer,
    /// What is not known may not fit.
    Fails,
}

impl<'a> Analysis<'a> {
    /// Whether every value of `a` is one of `b`, constraints aside.
    pub fn is_subtype(&self, a: &Type<'a>, b: &Type<'a>) -> bool {
        self.is_subtype_with(a, b, Doubt::Fits)
    }

    /// Whether `is b` holds for every value of `a`, which a condition or a type argument that is
    /// not known leaves open.
    pub fn is_always(&self, a: &Type<'a>, b: &Type<'a>) -> bool {
        !b.is_unknown() && !self.is_constrained(b) && self.is_subtype_with(a, b, Doubt::Fails)
    }

    fn is_subtype_with(&self, a: &Type<'a>, b: &Type<'a>, doubt: Doubt) -> bool {
        let is = |a: &Type<'a>, b: &Type<'a>| self.is_subtype_with(a, b, doubt);
        match (&a.kind, &b.kind) {
            (TypeKind::Unknown, _) if doubt == Doubt::Fails && !b.is_unknown() => {
                self.unaliased(b).is(self.base.any)
            }
            (TypeKind::Unknown | TypeKind::Nothing, _) | (_, TypeKind::Unknown) => true,
            _ if doubt == Doubt::ConstraintsDiffer
                && b.constraint.is_some()
                && a.constraint != b.constraint =>
            {
                false
            }
            (TypeKind::Alias(..), TypeKind::Alias(..)) if a.kind == b.kind => true,
            (TypeKind::Alias(..), _) => self.through_alias(a, true, |a| is(a, b)),
            (TypeKind::Union(sides), _) => is(&sides.0, b) && is(&sides.1, b),
            (TypeKind::Variable(a), TypeKind::Variable(b)) => a == b,
            (TypeKind::Module(a, _), TypeKind::Module(b, _)) => {
                self.with_supermodules(*a).contains(b)
            }
            (TypeKind::Class(a, _), TypeKind::Module(b, _)) => self.extends_module(*a, *b),
            (TypeKind::Literal(a), TypeKind::Literal(b)) => a == b,
            (_, TypeKind::Alias(..)) => self.through_alias(b, true, |b| is(a, b)),
            (_, TypeKind::Union(sides)) => is(a, &sides.0) || is(a, &sides.1),
            (_, TypeKind::Class(class, _)) => match a.kind {
                TypeKind::Class(own, _) => self.is_class_subtype((own, a), (*class, b), doubt),
                TypeKind::Module(..) => {
                    self.is_class_subtype((self.base.module_class, a), (*class, b), doubt)
                }
                TypeKind::Literal(_) => *class == self.base.string || *class == self.base.any,
                _ => *class == self.base.any,
            },
            _ => false,
        }
    }

    fn is_class_subtype(
        &self,
        (class, a): (Node<'a>, &Type<'a>),
        (superclass, b): (Node<'a>, &Type<'a>),
        doubt: Doubt,
    ) -> bool {
        // A type argument may differ by its constraint alone.
        let doubt = match doubt {
            Doubt::ConstraintsDiffer => Doubt::Fits,
            doubt => doubt,
        };
        superclass == self.base.any
            || (self.is_subclass(class, superclass)
                && self.compare_arguments((class, a), b, |a, b| self.is_subtype_with(a, b, doubt)))
    }

    /// Compares type arguments as the variance of their parameters asks for.
    ///
    /// Only the standard library has generic classes, and there each passes its
    /// last parameters on to its superclass in order.
    fn compare_arguments(
        &self,
        (class, a): (Node<'a>, &Type<'a>),
        b: &Type<'a>,
        fits: impl Fn(&Type<'a>, &Type<'a>) -> bool,
    ) -> bool {
        let parameters: Vec<_> = class.type_parameters().collect();
        let mut pairs = parameters
            .iter()
            .rev()
            .zip(a.arguments().iter().rev().zip(b.arguments().iter().rev()));
        pairs.all(|(parameter, (a, b))| {
            (parameter.has(Kind::In) || fits(a, b)) && (parameter.has(Kind::Out) || fits(b, a))
        })
    }

    /// Whether a type that is not a subtype of another could be narrowed to be
    /// one, so that the type system's limits may be all that is wrong.
    pub fn overlaps(&self, a: &Type<'a>, b: &Type<'a>) -> bool {
        match (&a.kind, &b.kind) {
            (TypeKind::Unknown | TypeKind::Nothing | TypeKind::Literal(_), _) => false,
            (TypeKind::Variable(_), _) => !self.unaliased(b).is_nothing(),
            (TypeKind::Alias(..), _) => self.through_alias(a, true, |a| self.overlaps(a, b)),
            (TypeKind::Union(sides), _) => [&sides.0, &sides.1]
                .into_iter()
                .any(|side| self.is_subtype(side, b) || self.overlaps(side, b)),
            (_, TypeKind::Alias(..)) => self.through_alias(b, true, |b| self.overlaps(a, b)),
            (_, TypeKind::Union(sides)) => self.overlaps(a, &sides.0) || self.overlaps(a, &sides.1),
            _ if self.has_unknown_parent(a) || self.has_unknown_parent(b) => true,
            (TypeKind::Class(a_class, _), TypeKind::Class(b_class, _)) => {
                if *a_class == self.base.any {
                    return true;
                }
                if a.arguments().is_empty() {
                    return b.arguments().is_empty() && self.is_subclass(*b_class, *a_class);
                }
                (self.is_subclass(*a_class, *b_class) || self.is_subclass(*b_class, *a_class))
                    && self.compare_arguments((*a_class, a), b, |a, b| {
                        self.is_subtype(a, b) || self.overlaps(a, b)
                    })
            }
            (
                TypeKind::Module(..) | TypeKind::Class(..),
                TypeKind::Module(..) | TypeKind::Class(..),
            ) => self.is_subtype(b, a),
            _ => true,
        }
    }

    /// Whether this is a class or a module's class that may inherit from anything.
    pub fn has_unknown_parent(&self, ty: &Type<'a>) -> bool {
        match ty.kind {
            TypeKind::Class(definition, _) | TypeKind::Module(definition, _) => {
                self.inherits_unknown(definition)
            }
            _ => false,
        }
    }

    /// What `a|b` is. A side that the other includes is left out, except that
    /// `String|"foo"` keeps the string for completion to offer.
    pub fn union(&self, a: Type<'a>, b: Type<'a>) -> Type<'a> {
        if a.constraint.is_none() || b.constraint.is_none() {
            let is_string = |ty: &Type<'a>| self.unaliased(ty).is(self.base.string);
            let (is_in_b, is_in_a) = (
                self.is_subtype_with(&a, &b, Doubt::ConstraintsDiffer),
                self.is_subtype_with(&b, &a, Doubt::ConstraintsDiffer),
            );
            // `Map|Map<String, Int>` can have any key.
            if is_in_b && is_in_a && a.has_unknown() {
                return a;
            }
            if is_in_b && !is_string(&b) {
                return b;
            }
            if is_in_a && !is_string(&a) {
                return a;
            }
        }
        TypeKind::Union((a, b).into()).into()
    }

    /// The union of any number of types, which is unknown for none.
    pub fn union_of(&self, types: impl IntoIterator<Item = Type<'a>>) -> Type<'a> {
        types
            .into_iter()
            .reduce(|a, b| self.union(a, b))
            .unwrap_or(Type::UNKNOWN)
    }

    // Type aliases.

    /// What an alias stands for, one step on.
    pub fn aliased(&self, alias: &Type<'a>) -> Type<'a> {
        let TypeKind::Alias(definition, _) = alias.kind else {
            return alias.clone();
        };
        self.type_of(
            definition.declared_type(),
            &Substitution::of(alias.bindings()),
        )
    }

    /// Asks something of what an alias stands for, or gives up with `otherwise`.
    pub(crate) fn through_alias<T>(
        &self,
        alias: &Type<'a>,
        otherwise: T,
        ask: impl FnOnce(&Type<'a>) -> T,
    ) -> T {
        if self.depth.get() == MAX_DEPTH {
            return otherwise;
        }
        self.depth.update(|depth| depth + 1);
        let answer = ask(&self.aliased(alias));
        self.depth.update(|depth| depth - 1);
        answer
    }

    /// What a type is once it is no alias. The parts of a union may still be.
    pub fn unaliased(&self, ty: &Type<'a>) -> Type<'a> {
        let mut ty = ty.clone();
        for _ in 0..MAX_DEPTH {
            if !matches!(ty.kind, TypeKind::Alias(..)) {
                return ty;
            }
            ty = self.aliased(&ty);
        }
        Type::UNKNOWN
    }

    /// The type as a class, if it is that of one: `"foo"` is a `String`.
    pub fn to_class(&self, ty: &Type<'a>) -> Option<Type<'a>> {
        let ty = self.unaliased(ty);
        match &ty.kind {
            TypeKind::Class(..) => Some(ty),
            TypeKind::Literal(_) => Some(Type::class(self.base.string)),
            // `Int(isEven)|Int(isPositive)` is only a union for its constraints.
            TypeKind::Union(sides)
                if sides.0.constraint.is_some() && sides.1.constraint.is_some() =>
            {
                let (left, right) = (self.to_class(&sides.0)?, self.to_class(&sides.1)?);
                match (&left.kind, &right.kind) {
                    (TypeKind::Class(a, _), TypeKind::Class(b, _)) if a == b => Some(left),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Whether a type has conditions that not every value of its class meets.
    pub fn is_constrained(&self, ty: &Type<'a>) -> bool {
        let is_constrained = |ty: &Type<'a>| self.is_constrained(ty);
        ty.constraint.is_some()
            || ty.arguments().iter().any(is_constrained)
            || match &ty.kind {
                TypeKind::Alias(alias, _) => self
                    .caches
                    .constrained_aliases
                    .get_or(*alias, || self.through_alias(ty, false, is_constrained)),
                TypeKind::Union(sides) => is_constrained(&sides.0) || is_constrained(&sides.1),
                _ => false,
            }
    }

    // Null.

    pub fn is_nullable(&self, ty: &Type<'a>) -> bool {
        self.is_subtype(&Type::class(self.base.null), ty)
    }

    /// `ty?`
    pub fn nullable(&self, ty: Type<'a>) -> Type<'a> {
        self.union(Type::class(self.base.null), ty)
    }

    /// The type without null.
    pub fn non_null(&self, ty: &Type<'a>) -> Type<'a> {
        match &ty.kind {
            TypeKind::Class(class, _) if *class == self.base.null => Type::NOTHING,
            TypeKind::Alias(..) => {
                let aliased = self.aliased(ty);
                if self.is_nullable(&aliased) {
                    self.non_null(&aliased)
                } else {
                    ty.clone()
                }
            }
            TypeKind::Union(sides) => {
                let (left, right) = &**sides;
                if left.is(self.base.null) {
                    self.non_null(right)
                } else if right.is(self.base.null) {
                    self.non_null(left)
                } else {
                    self.union(self.non_null(left), self.non_null(right))
                        .with_constraint(ty.constraint)
                }
            }
            _ => ty.clone(),
        }
    }

    // Objects.

    /// Whether a property that is given a type has a value without being given one.
    pub fn has_default(&self, written: Option<Node<'a>>) -> bool {
        self.is_nullable(&self.written_type(written))
            || self.has_own_default(
                &self.written_type(written.and_then(|it| self.marked_default(it)).or(written)),
            )
    }

    /// The alternative of a union that is marked with `*`, which types do not keep.
    fn marked_default(&self, written: Node<'a>) -> Option<Node<'a>> {
        match written.kind() {
            Kind::DefaultUnionType => written.type_child(),
            Kind::UnionType | Kind::ParenthesizedType | Kind::ConstrainedType => {
                written.types().find_map(|part| self.marked_default(part))
            }
            Kind::DeclaredType => {
                let alias = self
                    .type_definition(written)
                    .filter(|it| it.is(Kind::TypeAlias) && !self.is_recursive(*it))?;
                self.marked_default(alias.declared_type()?)
            }
            _ => None,
        }
    }

    fn has_own_default(&self, ty: &Type<'a>) -> bool {
        match &ty.kind {
            TypeKind::Unknown | TypeKind::Nothing | TypeKind::Variable(_) => false,
            TypeKind::Module(..) | TypeKind::Literal(_) => true,
            TypeKind::Class(class, _) => {
                self.is_subclass(*class, self.base.object) && !class.is_abstract()
            }
            TypeKind::Alias(..) => self.through_alias(ty, false, |ty| self.has_own_default(ty)),
            TypeKind::Union(sides) => self.has_own_default(&sides.0),
        }
    }

    pub fn is_amendable(&self, ty: &Type<'a>) -> bool {
        !self.amended(ty).is_nothing()
    }

    pub fn is_instantiable(&self, ty: &Type<'a>) -> bool {
        !self.instantiated(ty).is_nothing()
    }

    /// The type of `(x) { … }` where `x` has this type, or nothing if that cannot be.
    pub fn amended(&self, ty: &Type<'a>) -> Type<'a> {
        match &ty.kind {
            TypeKind::Unknown | TypeKind::Variable(_) | TypeKind::Module(..) => ty.clone(),
            TypeKind::Nothing | TypeKind::Literal(_) => Type::NOTHING,
            TypeKind::Class(class, _) => {
                if *class == self.base.class {
                    self.amended(&ty.argument(0))
                } else if self.is_function(*class) || self.is_subclass(*class, self.base.object) {
                    ty.clone()
                } else {
                    Type::NOTHING
                }
            }
            TypeKind::Alias(..) => self.keep_alias(ty, |ty| self.amended(ty)),
            TypeKind::Union(sides) => self
                .union(self.amended(&sides.0), self.amended(&sides.1))
                .with_constraint(ty.constraint),
        }
    }

    /// The type of `new T { … }` where `T` is this type, or nothing if that cannot be.
    pub fn instantiated(&self, ty: &Type<'a>) -> Type<'a> {
        match &ty.kind {
            TypeKind::Class(class, _) => {
                if class.is_external() || class.is_abstract() {
                    Type::NOTHING
                } else {
                    ty.clone()
                }
            }
            // A function cannot be made with `new`, but this one can.
            TypeKind::Alias(alias, _) if *alias == self.base.mixin => ty.clone(),
            TypeKind::Alias(..) => self.keep_alias(ty, |ty| self.instantiated(ty)),
            TypeKind::Union(sides) => {
                self.union(self.instantiated(&sides.0), self.instantiated(&sides.1))
            }
            _ => self.amended(ty),
        }
    }

    /// The type of `this` in the braces after something of this type.
    ///
    /// What cannot be amended is reported elsewhere, so it is unknown here.
    pub fn amending(&self, ty: &Type<'a>) -> Type<'a> {
        match &ty.kind {
            TypeKind::Module(..) => ty.clone(),
            TypeKind::Class(class, _) => {
                if self.is_subclass(*class, self.base.object) {
                    ty.clone()
                } else if *class == self.base.class {
                    self.amending(&ty.argument(0))
                } else if self.is_function(*class) {
                    self.amending(&self.final_result(ty))
                } else {
                    Type::UNKNOWN
                }
            }
            TypeKind::Alias(..) => self.through_alias(ty, Type::UNKNOWN, |ty| self.amending(ty)),
            TypeKind::Union(sides) => {
                let (left, right) = &**sides;
                if !self.is_amendable(left) {
                    self.amending(right)
                } else if !self.is_amendable(right) {
                    self.amending(left)
                } else {
                    self.union(self.amending(left), self.amending(right))
                        .with_constraint(ty.constraint)
                }
            }
            _ => Type::UNKNOWN,
        }
    }

    /// Changes what an alias stands for, or keeps its name if there is no change.
    pub(super) fn keep_alias(
        &self,
        alias: &Type<'a>,
        change: impl FnOnce(&Type<'a>) -> Type<'a>,
    ) -> Type<'a> {
        self.through_alias(alias, Type::UNKNOWN, |aliased| {
            let changed = change(aliased);
            if changed == *aliased {
                alias.clone()
            } else {
                changed
            }
        })
    }

    /// `C` for `(A) -> (B) -> C`.
    fn final_result(&self, function: &Type<'a>) -> Type<'a> {
        let mut result = function.clone();
        for _ in 0..MAX_DEPTH {
            match self.to_class(&result) {
                Some(class) if matches!(class.kind, TypeKind::Class(it, _) if self.is_function(it)) =>
                {
                    result = class.arguments().last().cloned().unwrap_or(Type::UNKNOWN);
                }
                _ => break,
            }
        }
        result
    }

    /// Whether a class is `Function` or one of `Function0` to `Function5`.
    pub fn is_function(&self, class: Node<'a>) -> bool {
        class == self.base.function || self.is_function_of_set_arity(class)
    }

    pub(super) fn is_function_of_set_arity(&self, class: Node<'a>) -> bool {
        (0..=5).any(|count| self.base.function_class(count) == Some(class))
    }

    /// Whether a member that was not found cannot be in some subtype either.
    pub fn is_closed(&self, ty: &Type<'a>) -> bool {
        match &ty.kind {
            TypeKind::Unknown => false,
            TypeKind::Nothing | TypeKind::Variable(_) | TypeKind::Literal(_) => true,
            TypeKind::Module(definition, _) | TypeKind::Class(definition, _) => {
                !definition.is_abstract_or_open()
            }
            TypeKind::Alias(..) => self.through_alias(ty, false, |ty| self.is_closed(ty)),
            TypeKind::Union(sides) => self.is_closed(&sides.0) && self.is_closed(&sides.1),
        }
    }

    /// Whether a member that was not found may be there all the same: a dynamic object has any
    /// property, and what comes from something that was not found is not known.
    pub fn may_have_more(&self, ty: &Type<'a>, is_property: bool) -> bool {
        let may_have_more = |ty: &Type<'a>| self.may_have_more(ty, is_property);
        match &ty.kind {
            TypeKind::Unknown => true,
            TypeKind::Class(class, _) if *class == self.base.dynamic => is_property,
            TypeKind::Alias(..) => self.through_alias(ty, true, may_have_more),
            TypeKind::Union(sides) => may_have_more(&sides.0) || may_have_more(&sides.1),
            _ => self.has_unknown_parent(ty),
        }
    }

    /// The definitions a type is made of.
    pub fn definitions(&self, ty: &Type<'a>) -> Vec<Node<'a>> {
        if ty.is_literals() {
            return vec![self.base.string];
        }
        let definition = |ty: &Type<'a>| match ty.kind {
            TypeKind::Variable(definition)
            | TypeKind::Module(definition, _)
            | TypeKind::Class(definition, _)
            | TypeKind::Alias(definition, _) => Some(definition),
            TypeKind::Literal(_) => Some(self.base.string),
            _ => None,
        };
        ty.alternatives()
            .into_iter()
            .filter_map(definition)
            .collect()
    }
}
