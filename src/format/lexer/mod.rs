//! Splits source into tokens.
//!
//! A string is several tokens, and the code interpolated in it is lexed like any other, so the
//! lexer keeps a stack of the strings it is inside.

mod numbers;
mod strings;

use strings::OpenString;

use super::{
    SyntaxError,
    token::{Span, Token, TokenKind},
};

type Lexed = Result<TokenKind, String>;

/// Every token of `source`, the last of which is the only [`TokenKind::EndOfFile`].
pub fn tokenize(source: &str) -> Result<Vec<Token>, SyntaxError> {
    let mut lexer = Lexer {
        source,
        start: 0,
        position: 0,
        line: 0,
        strings: Vec::new(),
    };
    let mut tokens = Vec::with_capacity(source.len() / 4 + 1);
    loop {
        let token = lexer.next().map_err(|message| SyntaxError {
            message,
            start: lexer.start,
            end: lexer.position,
        })?;
        tokens.push(token);
        if token.kind == TokenKind::EndOfFile {
            return Ok(tokens);
        }
    }
}

struct Lexer<'s> {
    source: &'s str,
    /// Where the current token starts.
    start: usize,
    position: usize,
    line: usize,
    strings: Vec<OpenString>,
}

impl<'s> Lexer<'s> {
    fn next(&mut self) -> Result<Token, String> {
        let string = self
            .strings
            .last()
            .copied()
            .filter(|string| !string.is_interpolating());
        let line_before = self.line;
        if string.is_none() {
            self.skip_whitespace();
        }
        self.start = self.position;
        let first_line = self.line;
        let kind = match string {
            Some(string) => self.string_part(string)?,
            None => self.code()?,
        };
        Ok(Token {
            kind,
            span: Span {
                start: self.start,
                end: self.position,
                first_line,
                last_line: self.line,
            },
            on_new_line: first_line > line_before,
        })
    }

    fn rest(&self) -> &'s str {
        &self.source[self.position..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let next = self.peek()?;
        self.position += next.len_utf8();
        self.line += usize::from(next == '\n');
        Some(next)
    }

    fn eat(&mut self, expected: char) -> bool {
        let found = self.peek() == Some(expected);
        if found {
            self.bump();
        }
        found
    }

    fn eat_while(&mut self, wanted: impl Fn(char) -> bool) {
        while self.peek().is_some_and(&wanted) {
            self.bump();
        }
    }

    fn skip_whitespace(&mut self) {
        self.eat_while(|c| matches!(c, ' ' | '\n' | '\t' | '\x0C' | '\r'));
    }

    /// The error for finding what comes next where `expected` should be.
    fn unexpected(&self, expected: &str) -> String {
        let found = self
            .peek()
            .map_or_else(|| "EOF".to_owned(), |c| c.to_string());
        did_you_mean(&found, expected)
    }

    fn code(&mut self) -> Lexed {
        use TokenKind as T;

        let Some(first) = self.bump() else {
            return Ok(T::EndOfFile);
        };
        Ok(match first {
            ';' => T::Semicolon,
            '(' => {
                if let Some(string) = self.strings.last_mut() {
                    string.open_parens += 1;
                }
                T::LParen
            }
            ')' => {
                if let Some(string) = self.strings.last_mut() {
                    string.open_parens -= 1;
                }
                T::RParen
            }
            '{' => T::LBrace,
            '}' => T::RBrace,
            ',' => T::Comma,
            '@' => T::At,
            ':' => T::Colon,
            '+' => T::Plus,
            '%' => T::Percent,
            ']' => T::RBracket,
            '[' if self.eat('[') => T::LPredicate,
            '[' => T::LBracket,
            '=' if self.eat('=') => T::Equal,
            '=' => T::Assign,
            '>' if self.eat('=') => T::GreaterEqual,
            '>' => T::Greater,
            '<' if self.eat('=') => T::LessEqual,
            '<' => T::Less,
            '-' if self.eat('>') => T::Arrow,
            '-' => T::Minus,
            '!' if self.eat('!') => T::NonNull,
            '!' if self.eat('=') => T::NotEqual,
            '!' => T::Not,
            '?' if self.eat('.') => T::QuestionDot,
            '?' if self.eat('?') => T::Coalesce,
            '?' => T::Question,
            '&' if self.eat('&') => T::And,
            '&' => return Err(did_you_mean("&", "&&")),
            '|' if self.eat('>') => T::Pipe,
            '|' if self.eat('|') => T::Or,
            '|' => T::Union,
            '*' if self.eat('*') => T::Power,
            '*' => T::Star,
            '~' if self.eat('/') => T::IntDivide,
            '~' => return Err(did_you_mean("~", "~/")),
            '.' if self.eat('.') => {
                if !self.eat('.') {
                    return Err(
                        "Unexpected character `..`. Did you mean `.`, `...` or `...?`?".to_owned(),
                    );
                }
                if self.eat('?') {
                    T::QuestionSpread
                } else {
                    T::Spread
                }
            }
            '.' if self.peek().is_some_and(|c| c.is_ascii_digit()) => self.number(first)?,
            '.' => T::Dot,
            '0'..='9' => self.number(first)?,
            '`' => self.quoted_identifier()?,
            '/' if self.eat('/') => {
                let kind = if self.peek() == Some('/') {
                    T::DocComment
                } else {
                    T::LineComment
                };
                self.skip_line();
                kind
            }
            '/' if self.eat('*') => self.block_comment()?,
            '/' => T::Slash,
            '"' => self.string_start(0),
            '#' if self.peek() == Some('!') => {
                self.skip_line();
                T::Shebang
            }
            '#' => self.pound_string_start()?,
            _ if is_identifier_start(first) => self.word(),
            _ => return Err(format!("Invalid identifier `{first}`.")),
        })
    }

    fn skip_line(&mut self) {
        self.eat_while(|c| !matches!(c, '\n' | '\r'));
    }

    fn block_comment(&mut self) -> Lexed {
        let rest = self.rest();
        let length = rest.find("*/").map(|end| end + "*/".len());
        let comment = &rest[..length.unwrap_or(rest.len())];
        self.position += comment.len();
        self.line += comment.matches('\n').count();
        length
            .map(|_| TokenKind::BlockComment)
            .ok_or_else(|| "Unexpected end of file.".to_owned())
    }

    fn quoted_identifier(&mut self) -> Lexed {
        self.eat_while(|c| !matches!(c, '`' | '\n' | '\r'));
        if self.eat('`') {
            Ok(TokenKind::Identifier)
        } else {
            Err(self.unexpected("backquote"))
        }
    }

    fn word(&mut self) -> TokenKind {
        self.eat_while(is_identifier_part);
        match TokenKind::of_word(&self.source[self.start..self.position]) {
            TokenKind::Import if self.eat('*') => TokenKind::ImportStar,
            TokenKind::Read if self.eat('*') => TokenKind::ReadStar,
            TokenKind::Read if self.eat('?') => TokenKind::ReadQuestion,
            kind => kind,
        }
    }
}

fn did_you_mean(found: &str, expected: &str) -> String {
    format!("Unexpected character `{found}`. Did you mean `{expected}`?")
}

/// Whether a word names something without backticks around it.
pub fn is_identifier(word: &str) -> bool {
    word.starts_with(is_identifier_start)
        && word.chars().all(is_identifier_part)
        && TokenKind::of_word(word) == TokenKind::Identifier
}

/// Pkl reads source as UTF-16 and classifies each unit alone, so a character that needs two is
/// never part of an unquoted identifier.
fn is_single_unit(c: char) -> bool {
    c.len_utf16() == 1
}

fn is_identifier_start(c: char) -> bool {
    matches!(c, '_' | '$') || is_single_unit(c) && unicode_ident::is_xid_start(c)
}

/// Whether a name can have a character in it, other than as its first.
pub fn is_identifier_part(c: char) -> bool {
    c == '$' || is_single_unit(c) && (unicode_ident::is_xid_continue(c) || is_ignorable(c))
}

/// Characters Java allows inside an identifier and Unicode does not: controls that are not
/// whitespace, and invisible formatting such as joiners.
fn is_ignorable(c: char) -> bool {
    matches!(
        c,
        '\0'..='\x08'
            | '\x0E'..='\x1B'
            | '\x7F'..='\u{9F}'
            | '\u{AD}'
            | '\u{600}'..='\u{605}'
            | '\u{61C}'
            | '\u{6DD}'
            | '\u{70F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
    )
}
