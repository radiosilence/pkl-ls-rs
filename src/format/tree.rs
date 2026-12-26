//! The syntax tree, which keeps every token in its place, comments included.
//!
//! Nodes live in one vector, where the children of a node are next to each other, so any run of
//! siblings is a slice and dropping the tree does not recurse.

use super::token::{Span, TokenKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// Punctuation, a keyword or an affix.
    Token(TokenKind),

    Module,
    ModuleDeclaration,
    ModuleDefinition,
    AmendsClause,
    ExtendsClause,
    ImportList,
    Import,
    ImportAlias,
    DocComment,
    DocCommentLine,
    Annotation,
    Modifier,
    ModifierList,
    Identifier,
    QualifiedIdentifier,

    TypeAlias,
    TypeAliasHeader,
    TypeAliasBody,
    Class,
    ClassHeader,
    ClassHeaderExtends,
    ClassBody,
    ClassBodyElements,
    /// A property of a class or an object.
    Property,
    PropertyHeader,
    PropertyHeaderBegin,
    PropertyBody,
    /// A method of a class or an object.
    Method,
    MethodHeader,
    MethodBody,

    TypeAnnotation,
    Parameter,
    ParameterList,
    ParameterListElements,
    TypeParameter,
    TypeParameterList,
    TypeParameterListElements,
    ArgumentList,
    ArgumentListElements,
    TypeArgumentList,
    TypeArgumentListElements,

    ObjectBody,
    ObjectParameterList,
    ObjectMembers,
    ObjectElement,
    ObjectEntry,
    ObjectEntryHeader,
    ObjectSpread,
    MemberPredicate,
    MemberPredicateHeader,
    WhenGenerator,
    WhenGeneratorHeader,
    ForGenerator,
    ForGeneratorHeader,
    ForGeneratorDefinition,
    ForGeneratorDefinitionHeader,

    /// `this`, `null`, a number and the other expressions of one token.
    LiteralExpr,
    ThrowExpr,
    TraceExpr,
    ReadExpr,
    ImportExpr,
    NewExpr,
    NewHeader,
    AmendsExpr,
    UnaryMinusExpr,
    LogicalNotExpr,
    NonNullExpr,
    /// An operation whose operator has this precedence.
    BinaryExpr(u8),
    Operator(TokenKind),
    FunctionLiteralExpr,
    FunctionLiteralBody,
    ParenthesizedExpr,
    SuperAccessExpr,
    SuperSubscriptExpr,
    SubscriptExpr,
    UnqualifiedAccessExpr,
    QualifiedAccessExpr,
    IfExpr,
    IfHeader,
    IfCondition,
    IfConditionExpr,
    IfThen,
    IfElse,
    LetExpr,
    LetParameterDefinition,
    LetParameter,

    /// A string without interpolation, where only a constant may go.
    StringConstant,
    StringExpr,
    MultilineStringExpr,
    StringChars,
    StringEscape,
    StringNewline,
    StringContinuation,

    /// `unknown`, `nothing`, `module` and `this`.
    KeywordType,
    StringLiteralType,
    DeclaredType,
    NullableType,
    ConstrainedType,
    ConstrainedTypeConstraint,
    ConstrainedTypeElements,
    UnionType,
    FunctionType,
    FunctionTypeParameters,
    ParenthesizedType,
    ParenthesizedTypeElements,
}

impl NodeKind {
    /// Whether this is a comment or a semicolon.
    pub fn is_affix(self) -> bool {
        matches!(self, Self::Token(token) if token.is_affix())
    }

    /// Whether this carries meaning of its own, as punctuation and affixes do not.
    pub fn is_proper(self) -> bool {
        !matches!(self, Self::Token(_) | Self::StringChars)
    }

    pub fn is_expression(self) -> bool {
        matches!(
            self,
            Self::LiteralExpr
                | Self::ThrowExpr
                | Self::TraceExpr
                | Self::ReadExpr
                | Self::ImportExpr
                | Self::NewExpr
                | Self::AmendsExpr
                | Self::UnaryMinusExpr
                | Self::LogicalNotExpr
                | Self::NonNullExpr
                | Self::BinaryExpr(_)
                | Self::FunctionLiteralExpr
                | Self::ParenthesizedExpr
                | Self::SuperAccessExpr
                | Self::SuperSubscriptExpr
                | Self::SubscriptExpr
                | Self::UnqualifiedAccessExpr
                | Self::QualifiedAccessExpr
                | Self::IfExpr
                | Self::LetExpr
                | Self::StringExpr
                | Self::MultilineStringExpr
        )
    }

    /// Whether this is part of the chain its `parent` is: `a.b` in `a.b.c`, or `1 + 2` in
    /// `1 + 2 - 3`.
    pub fn continues(self, parent: Self) -> bool {
        self == parent && matches!(self, Self::QualifiedAccessExpr | Self::BinaryExpr(_))
    }

    /// Whether this expression opens on the line of what introduces it, however long it is.
    pub fn hugs_previous(self) -> bool {
        matches!(
            self,
            Self::NewExpr | Self::AmendsExpr | Self::FunctionLiteralExpr
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub kind: NodeKind,
    pub span: Span,
    /// The bounds of the children in [`Tree::nodes`].
    pub first_child: usize,
    pub end_child: usize,
    /// How many levels are below this one, where a chain of one operator is a single level.
    pub depth: usize,
}

impl Node {
    pub fn leaf(kind: NodeKind, span: Span) -> Self {
        Self {
            kind,
            span,
            first_child: 0,
            end_child: 0,
            depth: 0,
        }
    }

    pub fn is(&self, token: TokenKind) -> bool {
        self.kind == NodeKind::Token(token)
    }
}

pub struct Tree {
    pub nodes: Vec<Node>,
    pub root: Node,
}

impl Tree {
    pub fn children(&self, node: &Node) -> &[Node] {
        &self.nodes[node.first_child..node.end_child]
    }

    /// A node of `kind` over some of the children of `parent`.
    pub fn slice(&self, kind: NodeKind, parent: &Node, start: usize, end: usize) -> Node {
        let first_child = parent.first_child + start;
        let end_child = parent.first_child + end;
        Node {
            kind,
            span: self.nodes[first_child]
                .span
                .to(self.nodes[end_child - 1].span),
            first_child,
            end_child,
            depth: parent.depth,
        }
    }

    /// The first descendants of `node`, from itself down to a leaf.
    pub fn leading<'a>(&'a self, node: &'a Node) -> impl Iterator<Item = &'a Node> {
        std::iter::successors(Some(node), |node| self.children(node).first())
    }

    /// The last leaf under `node`, or `node` itself.
    pub fn last_leaf<'a>(&'a self, node: &'a Node) -> &'a Node {
        std::iter::successors(Some(node), |node| self.children(node).last())
            .last()
            .unwrap_or(node)
    }

    /// The children of `node`, with any that continue a chain replaced by their own children, and
    /// so on down. A long chain is as deep as it is long, so this keeps its own stack.
    pub fn flatten(&self, node: &Node) -> Vec<Node> {
        let mut flat = Vec::new();
        let mut levels = vec![self.children(node).iter()];
        while let Some(level) = levels.last_mut() {
            match level.next() {
                Some(child) if child.kind.continues(node.kind) => {
                    levels.push(self.children(child).iter());
                }
                Some(child) => flat.push(*child),
                None => {
                    levels.pop();
                }
            }
        }
        flat
    }
}
