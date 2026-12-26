//! Types, with their names resolved to definitions.

use std::{fmt, ops::Deref, rc::Rc};

use crate::syntax::{Kind, Node};

/// The type of an expression or a definition.
#[derive(Clone, Debug, PartialEq)]
pub struct Type<'a> {
    pub kind: TypeKind<'a>,
    /// The `Foo(…)` this was written as, whose conditions a value has to meet.
    pub constraint: Option<Node<'a>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TypeKind<'a> {
    /// Nothing is known, so anything goes.
    Unknown,
    /// No value has this type.
    Nothing,
    /// A type parameter that nothing was put in for.
    Variable(Node<'a>),
    /// A module's own class, and the name it goes by where it is used.
    Module(Node<'a>, &'a str),
    /// A class, which functions have too.
    Class(Node<'a>, Arguments<'a>),
    Alias(Node<'a>, Arguments<'a>),
    /// The type of one particular string.
    Literal(Rc<str>),
    /// `A|B`. The type `A?` is `Null|A`.
    Union(Rc<(Type<'a>, Type<'a>)>),
}

/// One type for each type parameter of a definition.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arguments<'a>(Option<Rc<[Type<'a>]>>);

impl<'a> Arguments<'a> {
    /// What was not given is unknown, and what is too much is dropped.
    fn new(definition: Node<'a>, mut given: Vec<Type<'a>>) -> Self {
        let count = parameter_count(definition);
        given.resize(count, Type::UNKNOWN);
        Self((count > 0).then(|| given.into()))
    }
}

impl<'a> Deref for Arguments<'a> {
    type Target = [Type<'a>];

    fn deref(&self) -> &Self::Target {
        self.0.as_deref().unwrap_or_default()
    }
}

/// `pkl.base#TypeAlias` is taken to have a parameter, as `pkl.base#Class` has.
fn parameter_count(definition: Node<'_>) -> usize {
    let count = definition.type_parameters().count();
    if count == 0 && definition.is_external() && definition.name() == Some("TypeAlias") {
        return 1;
    }
    count
}

impl<'a> From<TypeKind<'a>> for Type<'a> {
    fn from(kind: TypeKind<'a>) -> Self {
        Self {
            kind,
            constraint: None,
        }
    }
}

impl<'a> Type<'a> {
    pub const UNKNOWN: Self = Self {
        kind: TypeKind::Unknown,
        constraint: None,
    };
    pub const NOTHING: Self = Self {
        kind: TypeKind::Nothing,
        constraint: None,
    };

    pub fn class(class: Node<'a>) -> Self {
        Self::generic(class, Vec::new())
    }

    /// A class with some of its type arguments.
    pub fn generic(class: Node<'a>, arguments: Vec<Self>) -> Self {
        TypeKind::Class(class, Arguments::new(class, arguments)).into()
    }

    pub(super) fn alias(alias: Node<'a>, arguments: Vec<Self>) -> Self {
        TypeKind::Alias(alias, Arguments::new(alias, arguments)).into()
    }

    pub fn literal(value: impl Into<Rc<str>>) -> Self {
        TypeKind::Literal(value.into()).into()
    }

    pub(super) fn with_constraint(self, constraint: Option<Node<'a>>) -> Self {
        // Neither type has values that a condition could tell apart.
        if matches!(self.kind, TypeKind::Unknown | TypeKind::Nothing) {
            return self;
        }
        Self { constraint, ..self }
    }

    pub fn is_unknown(&self) -> bool {
        matches!(self.kind, TypeKind::Unknown)
    }

    /// Whether nothing is known about this or some type argument of it.
    pub(super) fn has_unknown(&self) -> bool {
        self.is_unknown() || self.arguments().iter().any(Self::has_unknown)
    }

    pub fn is_nothing(&self) -> bool {
        matches!(self.kind, TypeKind::Nothing)
    }

    /// Whether this is a class, whatever its type arguments.
    pub fn is(&self, class: Node<'a>) -> bool {
        matches!(self.kind, TypeKind::Class(own, _) if own == class)
    }

    pub fn is_alias(&self, alias: Node<'a>) -> bool {
        matches!(self.kind, TypeKind::Alias(own, _) if own == alias)
    }

    /// A type argument, which is unknown if there is none.
    pub fn argument(&self, index: usize) -> Self {
        self.arguments()
            .get(index)
            .cloned()
            .unwrap_or(Self::UNKNOWN)
    }

    pub fn arguments(&self) -> &[Self] {
        match &self.kind {
            TypeKind::Class(_, arguments) | TypeKind::Alias(_, arguments) => arguments,
            _ => &[],
        }
    }

    /// What to put in for the type parameters of this type's definition.
    pub fn bindings(&self) -> Bindings<'a> {
        let (TypeKind::Class(definition, arguments) | TypeKind::Alias(definition, arguments)) =
            &self.kind
        else {
            return Bindings::default();
        };
        definition
            .type_parameters()
            .zip(arguments.iter().cloned())
            .collect()
    }

    /// Whether every alternative is the type of one string.
    pub fn is_literals(&self) -> bool {
        match &self.kind {
            TypeKind::Literal(_) => true,
            TypeKind::Union(sides) => sides.0.is_literals() && sides.1.is_literals(),
            _ => false,
        }
    }

    /// The alternatives of a union, or the type itself.
    pub fn alternatives(&self) -> Vec<&Self> {
        let mut alternatives = Vec::new();
        let mut rest = vec![self];
        while let Some(next) = rest.pop() {
            match &next.kind {
                TypeKind::Union(sides) => rest.extend([&sides.1, &sides.0]),
                _ => alternatives.push(next),
            }
        }
        alternatives
    }
}

/// What to put in for type parameters.
#[derive(Clone, Debug, Default)]
pub struct Bindings<'a>(Option<Rc<Vec<(Node<'a>, Type<'a>)>>>);

impl<'a> Bindings<'a> {
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub fn get(&self, parameter: Node<'a>) -> Option<&Type<'a>> {
        // What was added last counts.
        self.iter()
            .rev()
            .find(|(bound, _)| *bound == parameter)
            .map(|(_, ty)| ty)
    }

    pub fn iter(&self) -> std::slice::Iter<'_, (Node<'a>, Type<'a>)> {
        self.0.as_deref().map_or(&[][..], Vec::as_slice).iter()
    }

    pub fn with(&self, more: impl IntoIterator<Item = (Node<'a>, Type<'a>)>) -> Self {
        self.iter().cloned().chain(more).collect()
    }
}

impl<'a> FromIterator<(Node<'a>, Type<'a>)> for Bindings<'a> {
    fn from_iter<I: IntoIterator<Item = (Node<'a>, Type<'a>)>>(bindings: I) -> Self {
        let bindings: Vec<_> = bindings.into_iter().collect();
        Self((!bindings.is_empty()).then(|| Rc::new(bindings)))
    }
}

/// Whether a class of `pkl:base` is that of functions with a set number of parameters.
fn is_function_class(class: Node<'_>) -> bool {
    class.is_external()
        && class.name().is_some_and(|name| {
            name.strip_prefix("Function")
                .is_some_and(|count| count.len() == 1 && count.as_bytes()[0].is_ascii_digit())
        })
}

impl fmt::Display for Type<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            TypeKind::Unknown => f.write_str("unknown"),
            TypeKind::Nothing => f.write_str("nothing"),
            TypeKind::Module(_, name) => f.write_str(name),
            TypeKind::Variable(definition) => f.write_str(definition.name().unwrap_or("<type>")),
            TypeKind::Literal(value) => write!(f, "\"{value}\""),
            TypeKind::Class(class, arguments) if is_function_class(*class) => {
                let (result, parameters) = arguments.split_last().unwrap_or((&Type::UNKNOWN, &[]));
                write!(f, "({}) -> {result}", Joined(parameters))
            }
            TypeKind::Class(definition, arguments) | TypeKind::Alias(definition, arguments) => {
                f.write_str(definition.name().unwrap_or("<type>"))?;
                if arguments.iter().all(Type::is_unknown) {
                    return Ok(());
                }
                write!(f, "<{}>", Joined(arguments))
            }
            TypeKind::Union(sides) => {
                let (left, right) = &**sides;
                if !left.is_null() {
                    return write!(f, "{left} | {right}");
                }
                let is_compound = match &right.kind {
                    TypeKind::Union(_) => true,
                    TypeKind::Class(class, _) => is_function_class(*class),
                    _ => false,
                };
                if is_compound {
                    write!(f, "({right})?")
                } else {
                    write!(f, "{right}?")
                }
            }
        }
    }
}

impl Type<'_> {
    /// Whether this is `pkl.base#Null`, the one external class of that name.
    fn is_null(&self) -> bool {
        matches!(self.kind, TypeKind::Class(class, _)
            if class.is_external() && class.name() == Some("Null") && class.is(Kind::Class))
    }
}

struct Joined<'t, 'a>(&'t [Type<'a>]);

impl fmt::Display for Joined<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, ty) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{ty}")?;
        }
        Ok(())
    }
}
