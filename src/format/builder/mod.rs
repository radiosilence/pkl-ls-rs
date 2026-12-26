//! Lays out a syntax tree as a document.
//!
//! What must separate two nodes whatever they are part of, mostly because of comments, is decided
//! in [`join`]; the other modules only say what separates them otherwise.

mod access;
mod arguments;
mod declarations;
mod expressions;
mod imports;
mod join;
mod objects;
mod strings;
mod types;

use super::{
    GrammarVersion,
    doc::{Break, Doc},
    token::TokenKind as T,
    tree::{Node, NodeKind, Tree},
};

pub fn build<'s>(source: &'s str, tree: &Tree, version: GrammarVersion) -> Doc<'s> {
    Builder {
        source,
        tree,
        version,
        is_single_line: false,
    }
    .format(&tree.root)
}

#[derive(Clone, Copy)]
struct Builder<'s, 't> {
    source: &'s str,
    tree: &'t Tree,
    version: GrammarVersion,
    /// Whether this is code in a string that is on one line, where it stays however long that is.
    is_single_line: bool,
}

impl<'s, 't> Builder<'s, 't> {
    fn children(&self, node: &Node) -> &'t [Node] {
        self.tree.children(node)
    }

    fn text(&self, node: &Node) -> &'s str {
        node.span.text(self.source)
    }

    fn format(&self, node: &Node) -> Doc<'s> {
        use NodeKind as K;

        let children = self.children(node);
        match node.kind {
            K::Token(T::LineComment) => Doc::LineComment(self.text(node)),
            K::Token(_)
            | K::Modifier
            | K::Identifier
            | K::LiteralExpr
            | K::KeywordType
            | K::Operator(_)
            | K::StringConstant
            | K::StringLiteralType
            | K::StringChars
            | K::StringEscape
            | K::StringNewline
            | K::StringContinuation => Doc::Text(self.text(node)),

            K::DocCommentLine => self.doc_comment_line(node),
            K::DocComment
            | K::ObjectElement
            | K::ObjectSpread
            | K::NonNullExpr
            | K::SuperAccessExpr
            | K::SuperSubscriptExpr
            | K::SubscriptExpr
            | K::ImportExpr
            | K::UnaryMinusExpr
            | K::LogicalNotExpr
            | K::NullableType
            | K::PropertyBody => Doc::Concat(self.join(children, Break::Never)),
            K::MethodBody => Doc::group(self.join(children, Break::Never)),
            K::IfConditionExpr | K::IfThen => Doc::Indent(self.join(children, Break::Never)),
            K::MethodHeader => Doc::Concat(self.join(children, Break::Space)),
            K::TypeAliasHeader | K::TypeAnnotation => Doc::group(self.join(children, Break::Space)),
            K::Class | K::DeclaredType => Doc::Concat(self.join(children, self.space_or_line())),
            K::Annotation
            | K::Parameter
            | K::TypeParameter
            | K::ImportAlias
            | K::PropertyHeader
            | K::PropertyHeaderBegin
            | K::ObjectEntryHeader
            | K::MemberPredicateHeader
            | K::ForGeneratorDefinitionHeader
            | K::NewExpr
            | K::NewHeader
            | K::AmendsExpr => Doc::group(self.join(children, self.space_or_line())),
            K::ParameterListElements
            | K::TypeParameterListElements
            | K::TypeArgumentListElements
            | K::ConstrainedTypeElements
            | K::TypeAliasBody => Doc::Indent(self.join(children, self.space_or_line())),
            K::ClassHeaderExtends | K::ParenthesizedTypeElements => {
                Doc::Indent(vec![Doc::group(self.join(children, self.space_or_line()))])
            }

            K::Module => self.module(children),
            K::ModuleDeclaration => Doc::Concat(self.join(children, Break::BlankLine)),
            K::ModuleDefinition => self.module_definition(children),
            K::AmendsClause | K::ExtendsClause => self.module_clause(children),
            K::Import => self.import(children),
            K::ImportList => self.import_list(children),
            K::ModifierList => self.modifier_list(children),
            K::TypeAlias => self.type_alias(children),
            K::ClassHeader => group_on_space(self.join(children, self.space_or_line())),
            K::ClassBody => self.class_body(children),
            K::ClassBodyElements => self.class_body_elements(children),
            K::Property | K::ObjectEntry => self.property(children),
            K::Method => self.method(children),

            K::ParameterList
            | K::TypeParameterList
            | K::TypeArgumentList
            | K::ConstrainedTypeConstraint
            | K::FunctionTypeParameters => Doc::group(self.parameters(children)),
            K::ArgumentList => self.argument_list(node, false),
            K::ArgumentListElements => self.argument_list_elements(children),

            K::ObjectBody => self.object_body(children),
            K::ObjectParameterList => self.object_parameter_list(children),
            K::ObjectMembers => self.object_members(children),
            K::MemberPredicate => self.member_predicate(children),
            K::WhenGenerator => self.when_generator(children),
            K::WhenGeneratorHeader => self.when_generator_header(children),
            K::ForGenerator => self.for_generator(children),
            K::ForGeneratorHeader => self.for_generator_header(children),
            K::ForGeneratorDefinition => self.for_generator_definition(children),

            K::StringExpr => Doc::group(self.string_parts(children)),
            K::MultilineStringExpr => Doc::MultilineString(self.string_parts(children)),
            K::ThrowExpr | K::TraceExpr | K::ReadExpr => self.keyword_call(children),
            K::ParenthesizedExpr => self.parenthesized_expression(children),
            K::BinaryExpr(_) => self.binary_expression(node),
            K::FunctionLiteralExpr => self.function_literal(children),
            K::FunctionLiteralBody => self.function_literal_body(children),
            K::UnqualifiedAccessExpr => self.unqualified_access(children),
            K::QualifiedAccessExpr => self.qualified_access(node),
            K::QualifiedIdentifier => self.qualified_identifier(children),
            K::IfExpr => Doc::group(self.if_expression(node)),
            K::IfHeader => self.if_header(children),
            K::IfCondition | K::LetParameterDefinition | K::ParenthesizedType => {
                self.in_parentheses(children)
            }
            K::IfElse => self.if_else(children),
            K::LetExpr => Doc::group(self.let_expression(node)),
            K::LetParameter => Doc::Indent(vec![self.property(children)]),

            K::ConstrainedType => self.constrained_type(children),
            K::UnionType => self.union_type(children),
            K::FunctionType => self.function_type(children),
        }
    }

    /// `kind`, or what it is without a new line where there may be none.
    fn soft(&self, kind: Break) -> Break {
        if !self.is_single_line {
            return kind;
        }
        match kind {
            Break::Line | Break::CommaLine => Break::Never,
            Break::SpaceOrLine => Break::Space,
            Break::SemicolonOrLine => Break::Semicolon,
            _ => kind,
        }
    }

    fn line(&self) -> Break {
        self.soft(Break::Line)
    }

    fn space_or_line(&self) -> Break {
        self.soft(Break::SpaceOrLine)
    }

    /// What goes before the closing delimiter of a list, whose last item may have a comma.
    fn end_of_list(&self) -> Break {
        self.soft(match self.version {
            GrammarVersion::V1 => Break::Line,
            GrammarVersion::V2 => Break::CommaLine,
        })
    }

    /// A new line if the source `has_line`, or else as [`Self::space_or_line`].
    fn kept_line(&self, has_line: bool) -> Break {
        if has_line && !self.is_single_line {
            Break::ForcedLine
        } else {
            self.space_or_line()
        }
    }

    /// Children in parentheses, which are on lines of their own if they do not fit on one.
    fn in_parentheses(&self, children: &[Node]) -> Doc<'s> {
        if is_empty(children) {
            return Doc::Text("()");
        }
        Doc::group(self.join_by(children, |previous, next| {
            self.padding(previous, next, self.space_or_line())
        }))
    }

    /// A line beside a parenthesis, and `otherwise` between anything else.
    fn padding(&self, previous: &Node, next: &Node, otherwise: Break) -> Break {
        if previous.is(T::LParen) || next.is(T::RParen) {
            self.line()
        } else {
            otherwise
        }
    }
}

/// Indents from the first new line there may be, so that what a chain starts with stays put.
/// `grouped` is whether what is indented decides for itself if it fits.
fn indent_after_first_line(mut docs: Vec<Doc>, grouped: bool) -> Vec<Doc> {
    let first = docs.iter().position(|doc| {
        matches!(
            doc,
            Doc::Break(Break::SpaceOrLine | Break::ForcedLine | Break::Line)
        )
    });
    if let Some(first) = first {
        let indented = Doc::Indent(docs.split_off(first));
        docs.push(if grouped {
            Doc::group(vec![indented])
        } else {
            indented
        });
    }
    docs
}

/// Groups what follows each space with everything after it, so that the last spaces are the first
/// to become new lines.
fn group_on_space(mut docs: Vec<Doc>) -> Doc {
    // Each group is inside the one before, and there is no end to how many comments a header may
    // have, so past this many the rest share one.
    const MAX_GROUPS: usize = 50;

    let spaces: Vec<_> = (1..docs.len())
        .filter(|&index| matches!(docs[index], Doc::Break(Break::SpaceOrLine | Break::Space)))
        .take(MAX_GROUPS)
        .collect();
    for index in spaces.into_iter().rev() {
        let group = Doc::group(docs.split_off(index));
        docs.push(group);
    }
    Doc::group(docs)
}

/// Whether delimited `children` have nothing between the delimiters but perhaps semicolons, which
/// are not printed.
fn is_empty(children: &[Node]) -> bool {
    children
        .iter()
        .filter(|child| !child.is(T::Semicolon))
        .count()
        == 2
}
