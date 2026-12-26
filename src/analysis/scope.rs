//! What the names in expressions stand for.

use std::{ops::ControlFlow, rc::Rc};

use super::{Analysis, Bindings, Referenced, Type, TypeKind, members::Named};
use crate::syntax::{Kind, Node};

/// What a name stands for.
#[derive(Clone, Debug)]
pub enum Element<'a> {
    /// A definition, a parameter, or an import.
    Node(Node<'a>),
    /// A property of what a `Reference` refers to.
    Referenced(Rc<Referenced<'a>>),
}

impl<'a> Element<'a> {
    pub fn node(&self) -> Option<Node<'a>> {
        match self {
            Self::Node(node) => Some(*node),
            Self::Referenced(_) => None,
        }
    }
}

/// Where a name was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// In the text around it.
    Lexical,
    /// In `pkl:base`.
    Base,
    /// In a value: `this`, unless another was given.
    Member,
}

/// Which names to go through.
#[derive(Clone, Default)]
pub struct Lookup<'l, 'a> {
    /// Properties, parameters and imports, or else methods.
    pub is_property: bool,
    /// Whether classes and type aliases, which share the names of properties, count.
    pub includes_types: bool,
    /// The only name of interest, if there is one.
    pub wanted: Option<&'l str>,
    pub bindings: Bindings<'a>,
}

impl<'l, 'a> Lookup<'l, 'a> {
    pub fn named(name: &'l str, is_property: bool) -> Self {
        Self {
            is_property,
            includes_types: true,
            wanted: Some(name),
            bindings: Bindings::default(),
        }
    }
}

/// Something found on the way out from a place in the source.
pub enum Step<'s, 'a> {
    Element {
        name: &'s str,
        element: Element<'a>,
        bindings: &'s Bindings<'a>,
        scope: Scope,
    },
    /// `name is ty` holds here, or does not.
    TypeTest {
        name: &'s str,
        ty: Node<'a>,
        bindings: &'s Bindings<'a>,
        holds: bool,
    },
    /// `name != null` holds here.
    NotNull { name: &'s str },
}

pub(super) type Visit<'v, 'a> = &'v mut dyn FnMut(Step<'_, 'a>) -> ControlFlow<()>;

/// One lookup under way.
struct Walk<'w, 'a> {
    lookup: &'w Lookup<'w, 'a>,
    visit: Visit<'w, 'a>,
}

impl<'a> Walk<'_, 'a> {
    fn offer(&mut self, name: &str, node: Node<'a>, scope: Scope) -> ControlFlow<()> {
        if self.lookup.wanted.is_some_and(|wanted| wanted != name) {
            return ControlFlow::Continue(());
        }
        (self.visit)(Step::Element {
            name,
            element: Element::Node(node),
            bindings: &self.lookup.bindings,
            scope,
        })
    }

    fn offer_all(&mut self, mut nodes: impl Iterator<Item = Node<'a>>) -> ControlFlow<()> {
        nodes.try_for_each(|node| match node.name() {
            Some(name) => self.offer(name, node, Scope::Lexical),
            None => ControlFlow::Continue(()),
        })
    }

    fn offer_named(
        &mut self,
        named: &Named<'a>,
        bindings: &Bindings<'a>,
        scope: Scope,
    ) -> ControlFlow<()> {
        let mut offer = |name: &str, node| {
            (self.visit)(Step::Element {
                name,
                element: Element::Node(node),
                bindings,
                scope,
            })
        };
        match self.lookup.wanted {
            Some(name) => named
                .get(name)
                .map_or(ControlFlow::Continue(()), |node| offer(name, *node)),
            None => named.iter().try_for_each(|(name, node)| offer(name, *node)),
        }
    }
}

impl<'a> Analysis<'a> {
    /// Goes through what the names at some place can stand for, what is nearest first.
    ///
    /// `this` is the type of `this` there, for when it is known.
    pub fn each_in_scope(
        &self,
        position: Node<'a>,
        this: Option<&Type<'a>>,
        lookup: &Lookup<'_, 'a>,
        visit: Visit<'_, 'a>,
    ) -> ControlFlow<()> {
        let mut walk = Walk { lookup, visit };
        let mut skips_body = false;
        let mut previous = None;
        for node in position.upward() {
            match node.kind() {
                Kind::ObjectBody if skips_body => {
                    skips_body = is_generator_body(node);
                    self.each_fact_of_when(node, &mut walk)?;
                }
                Kind::ObjectBody if lookup.is_property => {
                    walk.offer_all(node.properties())?;
                    walk.offer_all(node.parameters())?;
                    self.each_fact_of_when(node, &mut walk)?;
                }
                Kind::ObjectBody => walk.offer_all(node.methods())?,
                Kind::Class if lookup.is_property => walk.offer_all(node.properties())?,
                Kind::Class => walk.offer_all(node.methods())?,
                Kind::Module if lookup.is_property => {
                    for import in &*self.imports(node) {
                        walk.offer(&import.name, import.node, Scope::Lexical)?;
                    }
                    let is_wanted = |kind: Kind| {
                        kind.is_property() || (lookup.includes_types && kind.is_type_def())
                    };
                    walk.offer_all(node.members().filter(|member| is_wanted(member.kind())))?;
                }
                Kind::Module => walk.offer_all(node.methods())?,
                // What a `for` goes through is outside of it.
                Kind::ForGenerator if lookup.is_property => {
                    if previous.is_some_and(|child: Node<'a>| child.is(Kind::ObjectBody)) {
                        walk.offer_all(node.parameters())?;
                    }
                }
                kind if kind.is_method() && lookup.is_property => {
                    walk.offer_all(node.parameters())?;
                }
                kind if kind.is_expr() => {
                    if lookup.is_property {
                        if kind == Kind::FunctionExpr {
                            walk.offer_all(node.parameters())?;
                        }
                        self.each_around_expr(node, &mut walk)?;
                    }
                    skips_body |= self.is_outside_of_body(node);
                }
                _ => {}
            }
            previous = Some(node);
        }
        let members = self.members(self.base.module);
        let named = match (lookup.is_property, lookup.includes_types) {
            (false, _) => &members.methods,
            (true, true) => &members.types_and_properties,
            (true, false) => &members.properties,
        };
        walk.offer_named(named, &Bindings::default(), Scope::Base)?;
        match this {
            Some(this) => self.each_member(this, lookup, walk.visit),
            None => self.each_member(
                &self.this_type(position, &lookup.bindings),
                lookup,
                walk.visit,
            ),
        }
    }

    /// Goes through what is known about `this` where an expression is.
    pub(super) fn each_fact_of_this(
        &self,
        expr: Node<'a>,
        bindings: &Bindings<'a>,
        visit: Visit<'_, 'a>,
    ) -> ControlFlow<()> {
        let lookup = Lookup {
            bindings: bindings.clone(),
            ..Lookup::named("this", true)
        };
        let mut walk = Walk {
            lookup: &lookup,
            visit,
        };
        // Whatever else is around an expression may have a `this` of its own.
        expr.upward()
            .take_while(|node| node.is_expr() || node.is(Kind::ArgumentList))
            .filter(|node| node.is_expr())
            .try_for_each(|node| self.each_around_expr(node, &mut walk))
    }

    /// What is known about an expression from the one it is directly in, and what that names.
    fn each_around_expr(&self, expr: Node<'a>, walk: &mut Walk<'_, 'a>) -> ControlFlow<()> {
        let Some(parent) = expr.parent() else {
            return ControlFlow::Continue(());
        };
        let index = || parent.exprs().position(|own| own == expr);
        let mut fact = |condition: Option<Node<'a>>, holds| match condition {
            Some(condition) => {
                self.each_fact(condition, holds, &walk.lookup.bindings, &mut *walk.visit)
            }
            None => ControlFlow::Continue(()),
        };
        match parent.kind() {
            Kind::LetExpr if index() == Some(1) => {
                walk.offer_all(parent.let_parameter().into_iter())
            }
            Kind::IfExpr if index() == Some(1) => fact(parent.expr(), true),
            Kind::IfExpr if index() == Some(2) => fact(parent.expr(), false),
            Kind::AndExpr if index() == Some(1) => fact(parent.expr(), true),
            Kind::OrExpr if index() == Some(1) => fact(parent.expr(), false),
            // Conditions are tested in order, up to the first that does not hold.
            Kind::ConstrainedType => {
                let before: Vec<_> = parent.exprs().take_while(|own| *own != expr).collect();
                before
                    .into_iter()
                    .try_rfold((), |(), own| fact(Some(own), true))
            }
            _ => ControlFlow::Continue(()),
        }
    }

    /// What is known in the body of a `when`, or of its `else`.
    fn each_fact_of_when(&self, body: Node<'a>, walk: &mut Walk<'_, 'a>) -> ControlFlow<()> {
        let when = body
            .parent()
            .filter(|parent| parent.is(Kind::WhenGenerator));
        let Some((when, condition)) = when.and_then(|when| Some((when, when.expr()?))) else {
            return ControlFlow::Continue(());
        };
        let holds = when.object_body() == Some(body);
        self.each_fact(condition, holds, &walk.lookup.bindings, &mut *walk.visit)
    }

    /// Goes through what follows for the types of names from a condition that holds, or does not.
    pub(super) fn each_fact(
        &self,
        condition: Node<'a>,
        holds: bool,
        bindings: &Bindings<'a>,
        visit: Visit<'_, 'a>,
    ) -> ControlFlow<()> {
        /// The name in `name is Foo` or `name != null`.
        fn subject(expr: Node<'_>) -> Option<&str> {
            match expr.kind() {
                Kind::UnqualifiedAccess if expr.is_property_access() => expr.name(),
                Kind::ThisExpr => Some("this"),
                _ => None,
            }
        }

        let both = if holds { Kind::AndExpr } else { Kind::OrExpr };
        match condition.kind() {
            Kind::ParenthesizedExpr => match condition.expr() {
                Some(inner) => self.each_fact(inner, holds, bindings, visit),
                None => ControlFlow::Continue(()),
            },
            Kind::NotExpr => match condition.expr() {
                Some(inner) => self.each_fact(inner, !holds, bindings, visit),
                None => ControlFlow::Continue(()),
            },
            kind if kind == both => {
                // The right side is evaluated knowing the left one, so it says more.
                let mut sides: Vec<_> = condition.exprs().collect();
                sides.reverse();
                sides
                    .into_iter()
                    .try_for_each(|side| self.each_fact(side, holds, bindings, visit))
            }
            Kind::TypeTestExpr => {
                match condition
                    .expr()
                    .and_then(subject)
                    .zip(condition.type_child())
                {
                    Some((name, ty)) => visit(Step::TypeTest {
                        name,
                        ty,
                        bindings,
                        holds,
                    }),
                    None => ControlFlow::Continue(()),
                }
            }
            Kind::EqualityExpr => {
                let is_unequal = condition.operator().is_some_and(|it| it.is(Kind::NotEqual));
                let Some((left, right)) = condition.operands().filter(|_| is_unequal == holds)
                else {
                    return ControlFlow::Continue(());
                };
                let compared = if right.is(Kind::NullExpr) {
                    subject(left)
                } else if left.is(Kind::NullExpr) {
                    subject(right)
                } else {
                    None
                };
                compared.map_or(ControlFlow::Continue(()), |name| {
                    visit(Step::NotNull { name })
                })
            }
            _ => ControlFlow::Continue(()),
        }
    }

    /// Goes through the members a value of some type has.
    pub fn each_member(
        &self,
        ty: &Type<'a>,
        lookup: &Lookup<'_, 'a>,
        visit: Visit<'_, 'a>,
    ) -> ControlFlow<()> {
        let of_class = |class, bindings: &Bindings<'a>, visit| {
            let members = self.members(class);
            let named = if lookup.is_property {
                &members.properties
            } else {
                &members.methods
            };
            Walk { lookup, visit }.offer_named(named, bindings, Scope::Member)
        };
        match &ty.kind {
            TypeKind::Unknown | TypeKind::Nothing | TypeKind::Variable(_) => {
                ControlFlow::Continue(())
            }
            TypeKind::Module(module, _) => {
                let members = self.members(*module);
                let named = match (lookup.is_property, lookup.includes_types) {
                    (false, _) => &members.methods,
                    (true, true) => &members.types_and_properties,
                    (true, false) => &members.properties,
                };
                Walk { lookup, visit }.offer_named(named, &Bindings::default(), Scope::Member)
            }
            TypeKind::Class(class, _) if lookup.is_property && self.is_reference(*class) => self
                .each_referenced(ty, lookup.wanted, &mut |referenced| {
                    visit(Step::Element {
                        name: &referenced.name.clone(),
                        element: Element::Referenced(referenced),
                        bindings: &Bindings::default(),
                        scope: Scope::Member,
                    })
                }),
            TypeKind::Class(class, _) => of_class(*class, &ty.bindings(), visit),
            TypeKind::Alias(..) => self.through_alias(ty, ControlFlow::Continue(()), |ty| {
                self.each_member(ty, lookup, visit)
            }),
            _ if ty.is_literals() => of_class(self.base.string, &Bindings::default(), visit),
            TypeKind::Union(sides) => {
                self.each_member(&sides.0, lookup, visit)?;
                self.each_member(&sides.1, lookup, visit)
            }
            TypeKind::Literal(_) => ControlFlow::Continue(()),
        }
    }

    /// What `foo`, `foo.bar` or `super.foo` stands for, and where that was found.
    /// An import is itself.
    pub fn access(&self, access: Node<'a>) -> Option<(Element<'a>, Scope)> {
        self.caches.accesses.get_or(access, || {
            self.find_access(access, access.is_property_access())
        })
    }

    /// What an access would stand for as a property, or as a method.
    pub fn find_access(&self, access: Node<'a>, is_property: bool) -> Option<(Element<'a>, Scope)> {
        let lookup = Lookup::named(access.name()?, is_property);
        if access.is(Kind::UnqualifiedAccess) {
            first(|visit| self.each_in_scope(access, None, &lookup, visit))
        } else {
            let receiver = self.receiver_type(access, &Bindings::default());
            first(|visit| self.each_member(&receiver, &lookup, visit))
        }
    }

    /// The member of a value of some type that has a name.
    pub fn find_member(&self, ty: &Type<'a>, name: &str, is_property: bool) -> Option<Element<'a>> {
        let lookup = Lookup::named(name, is_property);
        first(|visit| self.each_member(ty, &lookup, visit)).map(|(element, _)| element)
    }

    /// Like [`Analysis::access`], but an import is followed to its module.
    pub fn access_target(&self, access: Node<'a>) -> Option<Element<'a>> {
        let (element, _) = self.access(access)?;
        match element {
            Element::Node(import) if import.is(Kind::Import) && !import.is_glob() => {
                self.import_target(import).map(Element::Node)
            }
            _ => Some(element),
        }
    }

    /// The type of what is before the dot, which for `super.foo` is `this`.
    pub fn receiver_type(&self, access: Node<'a>, bindings: &Bindings<'a>) -> Type<'a> {
        if access.is(Kind::QualifiedAccess) {
            self.expr_type_with(access.expr(), bindings)
        } else {
            self.this_type(access, bindings)
        }
    }
}

/// Whether a body is part of the object around a `for` or a `when`, rather than an object itself.
pub fn is_generator_body(body: Node<'_>) -> bool {
    body.parent()
        .is_some_and(|parent| matches!(parent.kind(), Kind::ForGenerator | Kind::WhenGenerator))
}

/// The first thing that a lookup finds.
pub(super) fn first<'a>(
    look_up: impl FnOnce(Visit<'_, 'a>) -> ControlFlow<()>,
) -> Option<(Element<'a>, Scope)> {
    let mut found = None;
    let _ = look_up(&mut |step| match step {
        Step::Element { element, scope, .. } => {
            found = Some((element, scope));
            ControlFlow::Break(())
        }
        _ => ControlFlow::Continue(()),
    });
    found
}
