//! What the lexer finds in source: tokens, and where each one is.

/// The kind of a token. Escapes other than a line continuation are one kind, since nothing here
/// depends on what they stand for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Abstract,
    Amends,
    As,
    Class,
    Const,
    Else,
    Extends,
    External,
    False,
    Fixed,
    For,
    Function,
    Hidden,
    If,
    Import,
    ImportStar,
    In,
    Is,
    Let,
    Local,
    Module,
    New,
    Nothing,
    Null,
    Open,
    Out,
    Outer,
    Read,
    ReadStar,
    ReadQuestion,
    Super,
    This,
    Throw,
    Trace,
    True,
    TypeAlias,
    Unknown,
    When,
    Underscore,
    /// A word Pkl keeps for future use.
    Reserved,

    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    /// `[[`, which opens a member predicate. What closes one is two [`Self::RBracket`].
    LPredicate,
    Comma,
    Dot,
    QuestionDot,
    Coalesce,
    NonNull,
    At,
    Assign,
    Greater,
    Less,
    Not,
    Question,
    Colon,
    Arrow,
    Equal,
    NotEqual,
    LessEqual,
    GreaterEqual,
    And,
    Or,
    Plus,
    Minus,
    Power,
    Star,
    Slash,
    IntDivide,
    Percent,
    Union,
    Pipe,
    Spread,
    QuestionSpread,
    Semicolon,

    Int,
    Float,
    Identifier,
    LineComment,
    BlockComment,
    DocComment,
    Shebang,

    StringStart,
    MultilineStringStart,
    StringEnd,
    StringChars,
    StringEscape,
    StringNewline,
    /// A backslash and the newline it hides.
    StringContinuation,
    InterpolationStart,

    EndOfFile,
}

impl TokenKind {
    /// Whether this can stand between any two others without changing what they mean.
    pub fn is_affix(self) -> bool {
        matches!(
            self,
            Self::LineComment | Self::BlockComment | Self::Semicolon
        )
    }

    pub fn is_modifier(self) -> bool {
        matches!(
            self,
            Self::External
                | Self::Abstract
                | Self::Open
                | Self::Local
                | Self::Hidden
                | Self::Fixed
                | Self::Const
        )
    }

    /// Whether this is a word that cannot be an identifier.
    pub fn is_keyword(self) -> bool {
        // Keywords come first in the enum, and `Reserved` is the last of them.
        self as u8 <= Self::Reserved as u8
    }

    /// The keyword a whole word is, or an identifier.
    pub fn of_word(word: &str) -> Self {
        match word {
            "_" => Self::Underscore,
            "abstract" => Self::Abstract,
            "amends" => Self::Amends,
            "as" => Self::As,
            "class" => Self::Class,
            "const" => Self::Const,
            "else" => Self::Else,
            "extends" => Self::Extends,
            "external" => Self::External,
            "false" => Self::False,
            "fixed" => Self::Fixed,
            "for" => Self::For,
            "function" => Self::Function,
            "hidden" => Self::Hidden,
            "if" => Self::If,
            "import" => Self::Import,
            "in" => Self::In,
            "is" => Self::Is,
            "let" => Self::Let,
            "local" => Self::Local,
            "module" => Self::Module,
            "new" => Self::New,
            "nothing" => Self::Nothing,
            "null" => Self::Null,
            "open" => Self::Open,
            "out" => Self::Out,
            "outer" => Self::Outer,
            "read" => Self::Read,
            "super" => Self::Super,
            "this" => Self::This,
            "throw" => Self::Throw,
            "trace" => Self::Trace,
            "true" => Self::True,
            "typealias" => Self::TypeAlias,
            "unknown" => Self::Unknown,
            "when" => Self::When,
            "case" | "delete" | "override" | "protected" | "record" | "switch" | "vararg" => {
                Self::Reserved
            }
            _ => Self::Identifier,
        }
    }
}

/// Where something is: its bytes, and the lines it starts and ends on, counted from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub first_line: usize,
    pub last_line: usize,
}

impl Span {
    /// From the start of this to the end of `last`.
    pub fn to(self, last: Self) -> Self {
        Self {
            start: self.start,
            first_line: self.first_line,
            ..last
        }
    }

    pub fn text(self, source: &str) -> &str {
        &source[self.start..self.end]
    }

    /// How many line breaks there are between this and what follows it.
    pub fn lines_to(self, next: Self) -> usize {
        next.first_line.saturating_sub(self.last_line)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    /// Whether a line break separates this from the token before it.
    pub on_new_line: bool,
}
