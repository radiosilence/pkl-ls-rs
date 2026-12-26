//! What a node of the tree is.

use std::sync::LazyLock;

use super::grammar;

/// Declares [`Kind`], with the name the grammar gives each: a rule's name, or a token's text.
macro_rules! kinds {
    (
        nodes { $($node:ident = $($node_name:literal)|+,)* }
        tokens { $($token:ident = $($token_name:literal)|+,)* }
    ) => {
        /// What a node is. Nodes come before tokens, which have no children.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u8)]
        pub enum Kind {
            $($node,)*
            $($token,)*
        }

        impl Kind {
            /// `named` tells the rule `module` from the keyword.
            fn from_grammar(name: &str, named: bool) -> Option<Self> {
                match (named, name) {
                    $($((true, $node_name))|+ => Some(Self::$node),)*
                    (_, name) => match name {
                        $($($token_name)|+ => Some(Self::$token),)*
                        _ => None,
                    },
                }
            }

            /// A token's text, or what the grammar calls anything else.
            pub fn text(self) -> &'static str {
                match self {
                    $(Self::$node => [$($node_name),+][0],)*
                    $(Self::$token => [$($token_name),+][0],)*
                }
            }
        }
    };
}

kinds! {
    nodes {
        Error = "ERROR",
        Module = "module",
        ModuleHeader = "moduleHeader",
        ModuleClause = "moduleClause",
        ExtendsOrAmends = "extendsOrAmendsClause",
        Import = "importClause" | "importGlobClause",
        Class = "clazz",
        TypeAlias = "typeAlias",
        ClassProperty = "classProperty",
        ClassMethod = "classMethod",
        ClassBody = "classBody",
        ClassExtends = "classExtendsClause",
        MethodHeader = "methodHeader",
        Annotation = "annotation",
        TypeAnnotation = "typeAnnotation",
        ParameterList = "parameterList" | "objectBodyParameters",
        // Without an identifier it is `_`.
        Parameter = "typedIdentifier" | "blankIdentifier",
        ArgumentList = "argumentList",
        TypeArgumentList = "typeArgumentList",
        TypeParameterList = "typeParameterList",
        TypeParameter = "typeParameter",
        QualifiedIdentifier = "qualifiedIdentifier",
        StringConstant = "stringConstant",

        ObjectBody = "objectBody",
        ObjectProperty = "objectProperty",
        ObjectMethod = "objectMethod",
        ObjectEntry = "objectEntry",
        ObjectElement = "objectElement",
        MemberPredicate = "memberPredicate",
        ForGenerator = "forGenerator",
        WhenGenerator = "whenGenerator",
        ObjectSpread = "objectSpread",

        UnknownType = "unknownType",
        NothingType = "nothingType",
        ModuleType = "moduleType",
        ThisType = "thisType",
        StringLiteralType = "stringLiteralType",
        DeclaredType = "declaredType",
        ParenthesizedType = "parenthesizedType",
        NullableType = "nullableType",
        ConstrainedType = "constrainedType",
        UnionType = "unionType",
        DefaultUnionType = "defaultUnionType",
        FunctionType = "functionLiteralType",

        ThisExpr = "thisExpr",
        OuterExpr = "outerExpr",
        ModuleExpr = "moduleExpr",
        NullExpr = "nullLiteralExpr",
        TrueExpr = "trueLiteralExpr",
        FalseExpr = "falseLiteralExpr",
        IntExpr = "intLiteralExpr",
        FloatExpr = "floatLiteralExpr",
        StringExpr = "slStringLiteralExpr",
        MultilineStringExpr = "mlStringLiteralExpr",
        ThrowExpr = "throwExpr",
        TraceExpr = "traceExpr",
        ImportExpr = "importExpr",
        ReadExpr = "readExpr",
        UnqualifiedAccess = "unqualifiedAccessExpr",
        QualifiedAccess = "qualifiedAccessExpr",
        SuperAccess = "superAccessExpr",
        SubscriptExpr = "subscriptExpr",
        SuperSubscriptExpr = "superSubscriptExpr",
        NewExpr = "newExpr",
        AmendExpr = "amendExpr",
        NonNullExpr = "nonNullExpr",
        NegateExpr = "unaryMinusExpr",
        NotExpr = "logicalNotExpr",
        PowerExpr = "exponentiationExpr",
        MultiplyExpr = "multiplicativeExpr",
        AddExpr = "additiveExpr",
        CompareExpr = "comparisonExpr",
        EqualityExpr = "equalityExpr",
        AndExpr = "logicalAndExpr",
        OrExpr = "logicalOrExpr",
        PipeExpr = "pipeExpr",
        CoalesceExpr = "nullCoalesceExpr",
        TypeTestExpr = "typeTestExpr",
        TypeCastExpr = "typeCastExpr",
        IfExpr = "ifExpr",
        LetExpr = "letExpr",
        FunctionExpr = "functionLiteralExpr",
        ParenthesizedExpr = "parenthesizedExpr",

        DocComment = "docComment",
        LineComment = "lineComment",
        BlockComment = "blockComment",
        ShebangComment = "shebangComment",
    }
    tokens {
        Identifier = "identifier",
        StringPart = "slStringLiteralPart" | "mlStringLiteralPart",
        Escape = "escapeSequence",
        LineContinuation = "mlStringContinuation",
        // `"""` and `"` both open and close.
        Quote = "\"" | "#\"" | "##\"" | "###\"" | "####\"" | "#####\"" | "######\""
            | "\"#" | "\"##" | "\"###" | "\"####" | "\"#####" | "\"######"
            | "\"\"\"" | "#\"\"\"" | "##\"\"\"" | "###\"\"\"" | "####\"\"\"" | "#####\"\"\""
            | "######\"\"\"" | "\"\"\"#" | "\"\"\"##" | "\"\"\"###" | "\"\"\"####"
            | "\"\"\"#####" | "\"\"\"######",

        // The modifiers, which `Kind::is_modifier` takes to be adjacent.
        External = "external",
        Abstract = "abstract",
        Open = "open",
        Local = "local",
        Hidden = "hidden",
        Fixed = "fixed",
        Const = "const",

        Amends = "amends",
        As = "as",
        ClassKeyword = "class",
        Else = "else",
        Extends = "extends",
        False = "false",
        For = "for",
        Function = "function",
        If = "if",
        ImportKeyword = "import",
        ImportGlob = "import*",
        In = "in",
        Is = "is",
        Let = "let",
        ModuleKeyword = "module",
        New = "new",
        Nothing = "nothing",
        Null = "null",
        Out = "out",
        Outer = "outer",
        Read = "read",
        ReadGlob = "read*",
        ReadOrNull = "read?",
        Super = "super",
        This = "this",
        Throw = "throw",
        Trace = "trace",
        True = "true",
        TypeAliasKeyword = "typealias",
        Unknown = "unknown",
        When = "when",

        LParen = "(",
        RParen = ")",
        LBrace = "{",
        RBrace = "}",
        LBracket = "[",
        RBracket = "]",
        LPredicate = "[[",
        RPredicate = "]]",
        Comma = ",",
        Dot = ".",
        QuestionDot = "?.",
        Coalesce = "??",
        NonNull = "!!",
        At = "@",
        Assign = "=",
        Greater = ">",
        Less = "<",
        Bang = "!",
        Question = "?",
        Colon = ":",
        Arrow = "->",
        Equal = "==",
        NotEqual = "!=",
        LessEqual = "<=",
        GreaterEqual = ">=",
        And = "&&",
        Or = "||",
        Plus = "+",
        Minus = "-",
        Power = "**",
        Star = "*",
        Slash = "/",
        IntDivide = "~/",
        Percent = "%",
        Pipe = "|",
        PipeInto = "|>",
        Spread = "...",
        SpreadOrNull = "...?",
    }
}

/// The kind of each of the grammar's symbols, by its number.
static BY_SYMBOL: LazyLock<Vec<Option<Kind>>> = LazyLock::new(|| {
    let language = grammar::language();
    (0..language.node_kind_count())
        .map(|symbol| {
            // Symbols are numbered in 16 bits, so every index fits.
            let symbol = u16::try_from(symbol).ok()?;
            let name = language.node_kind_for_id(symbol)?;
            Kind::from_grammar(name, language.node_kind_is_named(symbol))
        })
        .collect()
});

impl Kind {
    /// `None` for what the tree leaves out, such as an unnamed end of line.
    pub(super) fn of(node: tree_sitter::Node<'_>) -> Option<Self> {
        if node.is_error() {
            return Some(Self::Error);
        }
        BY_SYMBOL
            .get(usize::from(node.kind_id()))
            .copied()
            .flatten()
    }

    pub fn is_token(self) -> bool {
        self >= Self::Identifier
    }

    /// Whether this is a token that is no word.
    pub fn is_punctuation(self) -> bool {
        self >= Self::LParen || self == Self::Quote
    }

    pub fn is_expr(self) -> bool {
        (Self::ThisExpr..=Self::ParenthesizedExpr).contains(&self)
    }

    pub fn is_type(self) -> bool {
        (Self::UnknownType..=Self::FunctionType).contains(&self)
    }

    pub fn is_comment(self) -> bool {
        (Self::DocComment..=Self::ShebangComment).contains(&self)
    }

    pub fn is_modifier(self) -> bool {
        (Self::External..=Self::Const).contains(&self)
    }

    pub fn is_binary_expr(self) -> bool {
        (Self::PowerExpr..=Self::CoalesceExpr).contains(&self) || self == Self::SubscriptExpr
    }

    /// `foo`, `foo.bar` or `super.foo`, with or without arguments.
    pub fn is_access(self) -> bool {
        (Self::UnqualifiedAccess..=Self::SuperAccess).contains(&self)
    }

    /// A class or a type alias.
    pub fn is_type_def(self) -> bool {
        matches!(self, Self::Class | Self::TypeAlias)
    }

    pub fn is_property(self) -> bool {
        matches!(self, Self::ClassProperty | Self::ObjectProperty)
    }

    pub fn is_method(self) -> bool {
        matches!(self, Self::ClassMethod | Self::ObjectMethod)
    }

    /// What a module or a class declares.
    pub fn is_module_member(self) -> bool {
        (Self::Class..=Self::ClassMethod).contains(&self)
    }

    pub fn is_object_member(self) -> bool {
        (Self::ObjectProperty..=Self::ObjectSpread).contains(&self)
    }

    /// `import`, `amends` and `extends`, which name a module in a string.
    pub fn has_module_uri(self) -> bool {
        matches!(
            self,
            Self::Import | Self::ImportExpr | Self::ExtendsOrAmends
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_visible_symbol_of_the_grammar_has_a_kind() {
        let language = grammar::language();
        let unknown: Vec<_> = (0..language.node_kind_count())
            .filter_map(|symbol| u16::try_from(symbol).ok())
            .filter(|symbol| language.node_kind_is_visible(*symbol))
            .filter(|symbol| BY_SYMBOL[usize::from(*symbol)].is_none())
            .filter_map(|symbol| language.node_kind_for_id(symbol))
            .collect();
        // How comments and interpolations open, and nodes that the tree leaves out.
        let left_out = |name: &str| {
            matches!(name, "#!" | "//$" | "modifier" | "stringInterpolation")
                || (name.starts_with('\\') && name.ends_with('('))
        };
        let missing: Vec<_> = unknown.into_iter().filter(|name| !left_out(name)).collect();
        assert_eq!(missing, Vec::<&str>::new());
    }
}
