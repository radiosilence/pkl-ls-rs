//! What a node of each kind is made of.
//!
//! Source is often half-written, so everything here may be absent. A method is
//! for the kinds its documentation names and finds nothing in others.

use super::{Kind, Node, strings::unescape_identifier};

impl<'t> Node<'t> {
    /// The module this is in.
    pub fn module(self) -> Self {
        self.tree().root()
    }

    /// The identifier that names a declaration, a parameter, an access or a type.
    pub fn identifier(self) -> Option<Self> {
        match self.kind() {
            Kind::ClassMethod | Kind::ObjectMethod => {
                self.child_of(Kind::MethodHeader)?.identifier()
            }
            Kind::DeclaredType => self.qualified_identifiers().last(),
            _ => self.child_of(Kind::Identifier),
        }
    }

    /// The text of [`Node::identifier`], without the backticks it may be quoted with.
    pub fn name(self) -> Option<&'t str> {
        self.identifier()
            .map(|identifier| unescape_identifier(identifier.text()))
    }

    /// The identifiers of a dotted name.
    pub fn qualified_identifiers(self) -> impl Iterator<Item = Self> + Clone {
        let name = match self.kind() {
            Kind::QualifiedIdentifier => Some(self),
            _ => self.child_of(Kind::QualifiedIdentifier),
        };
        name.into_iter()
            .flat_map(|name| name.children().filter(|child| child.is(Kind::Identifier)))
    }

    /// The module a type's name is qualified with, as `foo` in `foo.Bar`.
    pub fn type_qualifier(self) -> Option<Self> {
        let mut identifiers = self.qualified_identifiers();
        let first = identifiers.next()?;
        identifiers.next().map(|_| first)
    }

    /// What a definition's modifiers are written in, which a module may not have.
    pub fn modified(self) -> Option<Self> {
        match self.kind() {
            Kind::ClassMethod | Kind::ObjectMethod => self.child_of(Kind::MethodHeader),
            Kind::Module => self.module_clause(),
            _ => Some(self),
        }
    }

    pub fn modifiers(self) -> impl Iterator<Item = Self> {
        self.modified()
            .into_iter()
            .flat_map(|owner| owner.children_of(Kind::is_modifier))
    }

    pub fn has_modifier(self, modifier: Kind) -> bool {
        self.modifiers().any(|node| node.is(modifier))
    }

    pub fn is_local(self) -> bool {
        self.has_modifier(Kind::Local)
    }

    pub fn is_const(self) -> bool {
        self.has_modifier(Kind::Const)
    }

    pub fn is_fixed_or_const(self) -> bool {
        self.modifiers()
            .any(|node| matches!(node.kind(), Kind::Const | Kind::Fixed))
    }

    pub fn is_abstract(self) -> bool {
        self.has_modifier(Kind::Abstract)
    }

    pub fn is_abstract_or_open(self) -> bool {
        self.modifiers()
            .any(|node| matches!(node.kind(), Kind::Abstract | Kind::Open))
    }

    pub fn is_external(self) -> bool {
        self.has_modifier(Kind::External)
    }

    /// The documentation of a declaration, or of a module through its header.
    pub fn doc_comment(self) -> Option<Self> {
        match self.kind() {
            Kind::Module => self.header()?.doc_comment(),
            _ => self.child_of(Kind::DocComment),
        }
    }

    pub fn annotations(self) -> impl Iterator<Item = Self> {
        let owner = if self.is(Kind::Module) {
            self.header()
        } else {
            Some(self)
        };
        owner
            .into_iter()
            .flat_map(|owner| owner.children_of(|kind| kind == Kind::Annotation))
    }

    // Modules.

    pub fn header(self) -> Option<Self> {
        // It comes before anything else, and a module without one can have thousands of members.
        let is_later = |kind: Kind| kind == Kind::Import || kind.is_module_member();
        self.child(|kind| kind == Kind::ModuleHeader || is_later(kind))
            .filter(|first| first.is(Kind::ModuleHeader))
    }

    pub fn module_clause(self) -> Option<Self> {
        self.header()?.child_of(Kind::ModuleClause)
    }

    /// The `extends` or `amends` clause of a module.
    pub fn extends_or_amends(self) -> Option<Self> {
        self.header()?.child_of(Kind::ExtendsOrAmends)
    }

    /// Whether a module amends another.
    pub fn is_amends(self) -> bool {
        self.extends_or_amends()
            .is_some_and(|clause| clause.has(Kind::Amends))
    }

    pub fn imports(self) -> impl Iterator<Item = Self> {
        self.children_of(|kind| kind == Kind::Import)
    }

    /// The string an import, or an `extends` or `amends` clause, names a module in.
    pub fn module_uri(self) -> Option<Self> {
        self.child_of(Kind::StringConstant)
    }

    /// Whether an import or a `read` takes a pattern.
    pub fn is_glob(self) -> bool {
        self.children()
            .any(|child| matches!(child.kind(), Kind::ImportGlob | Kind::ReadGlob))
    }

    // Members.

    /// What a module or a class declares, or what is in an object's body.
    pub fn members(self) -> impl Iterator<Item = Self> {
        let owner = if self.is(Kind::Class) {
            self.child_of(Kind::ClassBody)
        } else {
            Some(self)
        };
        owner.into_iter().flat_map(|owner| {
            owner.children_of(|kind| kind.is_module_member() || kind.is_object_member())
        })
    }

    pub fn properties(self) -> impl Iterator<Item = Self> {
        self.members().filter(|member| member.kind().is_property())
    }

    pub fn methods(self) -> impl Iterator<Item = Self> {
        self.members().filter(|member| member.kind().is_method())
    }

    /// The class or module that declares a member.
    pub fn owner(self) -> Option<Self> {
        self.enclosing(|kind| matches!(kind, Kind::Class | Kind::Module))
    }

    /// The type a class extends.
    pub fn superclass_type(self) -> Option<Self> {
        self.child_of(Kind::ClassExtends)?.type_child()
    }

    /// The type given to a property or a parameter, a method's result, or what a
    /// type alias stands for.
    pub fn declared_type(self) -> Option<Self> {
        match self.kind() {
            Kind::ClassMethod | Kind::ObjectMethod => {
                self.child_of(Kind::MethodHeader)?.declared_type()
            }
            Kind::TypeAlias => self.type_child(),
            _ => self.child_of(Kind::TypeAnnotation)?.type_child(),
        }
    }

    /// The expression after a member's `=`, or an element's own.
    pub fn value(self) -> Option<Self> {
        match self.kind() {
            Kind::ObjectEntry | Kind::MemberPredicate => self
                .children()
                .skip_while(|child| !child.is(Kind::Assign))
                .find(|child| child.is_expr()),
            _ => self.expr(),
        }
    }

    /// An entry's key, or a predicate's condition.
    pub fn key(self) -> Option<Self> {
        self.children()
            .take_while(|child| !matches!(child.kind(), Kind::RBracket | Kind::RPredicate))
            .find(|child| child.is_expr())
    }

    pub fn object_body(self) -> Option<Self> {
        self.child_of(Kind::ObjectBody)
    }

    pub fn object_bodies(self) -> impl Iterator<Item = Self> {
        self.children_of(|kind| kind == Kind::ObjectBody)
    }

    /// The parameters of a method, a function, an object's body or a `for`.
    pub fn parameters(self) -> impl Iterator<Item = Self> {
        let owner = match self.kind() {
            Kind::ForGenerator | Kind::ParameterList => Some(self),
            _ => self.parameter_list(),
        };
        owner
            .into_iter()
            .flat_map(|owner| owner.children_of(|kind| kind == Kind::Parameter))
    }

    pub fn parameter_list(self) -> Option<Self> {
        match self.kind() {
            Kind::ClassMethod | Kind::ObjectMethod => {
                self.child_of(Kind::MethodHeader)?.parameter_list()
            }
            _ => self.child_of(Kind::ParameterList),
        }
    }

    /// The type parameters of a method, a class or a type alias.
    pub fn type_parameters(self) -> impl Iterator<Item = Self> {
        let owner = match self.kind() {
            Kind::ClassMethod | Kind::ObjectMethod => self.child_of(Kind::MethodHeader),
            _ => Some(self),
        };
        owner
            .and_then(|owner| owner.child_of(Kind::TypeParameterList))
            .into_iter()
            .flat_map(|list| list.children_of(|kind| kind == Kind::TypeParameter))
    }

    pub fn type_argument_list(self) -> Option<Self> {
        self.child_of(Kind::TypeArgumentList)
    }

    pub fn type_arguments(self) -> impl Iterator<Item = Self> {
        self.type_argument_list().into_iter().flat_map(Self::types)
    }

    // Expressions and types.

    pub fn is_expr(self) -> bool {
        self.kind().is_expr()
    }

    /// The first expression directly in this node: an access's receiver, a
    /// condition, an operand, or what is in brackets.
    pub fn expr(self) -> Option<Self> {
        self.child(Kind::is_expr)
    }

    /// The expressions directly in this node: both operands, say, or a
    /// condition and its two outcomes.
    pub fn exprs(self) -> impl Iterator<Item = Self> {
        self.children_of(Kind::is_expr)
    }

    /// The first type directly in this node.
    pub fn type_child(self) -> Option<Self> {
        self.child(Kind::is_type)
    }

    pub fn types(self) -> impl Iterator<Item = Self> {
        self.children_of(Kind::is_type)
    }

    /// Both sides of a binary expression.
    pub fn operands(self) -> Option<(Self, Self)> {
        let mut exprs = self.exprs();
        exprs.next().zip(exprs.next())
    }

    /// What a binary expression, a type test or a cast does.
    pub fn operator(self) -> Option<Self> {
        self.child(Kind::is_token)
    }

    /// `None` when an access has no argument list and so reads a property.
    pub fn argument_list(self) -> Option<Self> {
        self.child_of(Kind::ArgumentList)
    }

    pub fn arguments(self) -> impl Iterator<Item = Self> {
        self.argument_list().into_iter().flat_map(Self::exprs)
    }

    pub fn is_property_access(self) -> bool {
        self.argument_list().is_none()
    }

    /// Whether an access is `?.`.
    pub fn is_null_safe(self) -> bool {
        self.has(Kind::QuestionDot)
    }

    /// The parameter a `let` binds.
    pub fn let_parameter(self) -> Option<Self> {
        self.child_of(Kind::Parameter)
    }

    /// Whether everything in an object's body has to be `const`.
    pub fn is_const_scope(self) -> bool {
        self.ancestors()
            .filter(|node| node.kind().is_property() || node.kind().is_method())
            .any(Self::is_const)
    }
}
