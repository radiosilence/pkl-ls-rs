//! Builds a syntax tree from tokens by recursive descent.
//!
//! Finished nodes wait on one stack until their parent closes over them, so a parse method leaves
//! what it parsed on top of the stack, and "from `start`" below means the nodes above that height.

mod expressions;
mod module;
mod objects;
mod speculation;
mod strings;
mod types;

use rustc_hash::FxHashMap;

use super::{
    SyntaxError,
    lexer::tokenize,
    token::{Span, Token, TokenKind},
    tree::{Node, NodeKind, Tree},
};

type Parsed<T = ()> = Result<T, SyntaxError>;

/// How deeply expressions, types and object bodies may nest, which is what parsing recurses over.
///
/// An unoptimised build runs out of the 2 MiB of stack a thread gets by default at 276 levels of
/// the kind that takes the most.
const MAX_NESTING: usize = 200;
/// How many levels the tree may have, which is what laying it out recurses over: as above, that
/// runs out at 788. An object in an object is three levels.
const MAX_DEPTH: usize = 600;

const TOO_DEEP: &str = "Code is nested too deeply, or contains too many chained operations.";

pub fn parse(source: &str) -> Result<Tree, SyntaxError> {
    let tokens = tokenize(source)?;
    let mut parser = Parser {
        source,
        nodes: Vec::with_capacity(tokens.len() * 2),
        finished: Vec::new(),
        tokens,
        cursor: 0,
        nesting: 0,
        speculated: FxHashMap::default(),
        speculated_tokens: 0,
        type_argument_candidates: None,
    };
    parser.module()?;
    let root = parser
        .finished
        .pop()
        .expect("a module closes over everything before it");
    if root.depth > MAX_DEPTH {
        return Err(error(TOO_DEEP, root.span));
    }
    Ok(Tree {
        nodes: parser.nodes,
        root,
    })
}

struct Parser<'s> {
    source: &'s str,
    tokens: Vec<Token>,
    /// The next token, which is never past the end of the file.
    cursor: usize,
    /// Nodes that have a parent, where siblings are next to each other.
    nodes: Vec<Node>,
    /// Nodes still waiting for a parent.
    finished: Vec<Node>,
    nesting: usize,
    /// What looking ahead from a token found, so that nested lookahead is not repeated.
    speculated: FxHashMap<usize, bool>,
    speculated_tokens: usize,
    /// The tokens that may open a type argument list, once one has been asked about.
    type_argument_candidates: Option<Vec<usize>>,
}

/// The next token that is not a comment or a semicolon.
#[derive(Clone, Copy)]
struct Ahead {
    token: Token,
    after_semicolon: bool,
}

impl Ahead {
    /// Whether this opens a list that belongs to what is before it.
    fn opens_on_same_line(self, kind: TokenKind) -> bool {
        self.token.kind == kind && !self.after_semicolon && !self.token.on_new_line
    }
}

fn error(message: impl Into<String>, span: Span) -> SyntaxError {
    SyntaxError {
        message: message.into(),
        start: span.start,
        end: span.end,
    }
}

impl<'s> Parser<'s> {
    fn token(&self) -> Token {
        self.tokens[self.cursor]
    }

    fn peek(&self) -> TokenKind {
        self.token().kind
    }

    /// The first token from `index` that is not an affix. The end of the file is not one.
    fn past_affixes(&self, mut index: usize) -> usize {
        while self.tokens[index].kind.is_affix() {
            index += 1;
        }
        index
    }

    fn ahead(&self) -> Ahead {
        let index = self.past_affixes(self.cursor);
        Ahead {
            token: self.tokens[index],
            after_semicolon: self.tokens[self.cursor..index]
                .iter()
                .any(|token| token.kind == TokenKind::Semicolon),
        }
    }

    fn peek_ahead(&self) -> TokenKind {
        self.tokens[self.past_affixes(self.cursor)].kind
    }

    fn advance(&mut self) {
        self.cursor = (self.cursor + 1).min(self.tokens.len() - 1);
    }

    /// The height of the stack, for [`Self::close`] to close from.
    fn open(&self) -> usize {
        self.finished.len()
    }

    /// Makes one node of `kind` of the nodes from `start`, of which there must be one.
    fn close(&mut self, start: usize, kind: NodeKind) {
        let children = &self.finished[start..];
        let span = children[0].span.to(children[children.len() - 1].span);
        let depth = children
            .iter()
            .map(|child| child.depth + usize::from(!child.kind.continues(kind)))
            .max()
            .unwrap_or_default();
        let first_child = self.nodes.len();
        self.nodes.extend(self.finished.drain(start..));
        self.finished.push(Node {
            kind,
            span,
            first_child,
            end_child: self.nodes.len(),
            depth,
        });
    }

    /// Makes the next token a node of `kind`.
    fn leaf(&mut self, kind: NodeKind) {
        self.finished.push(Node::leaf(kind, self.token().span));
        self.advance();
    }

    /// Makes the next token a node that is only that token.
    fn bump(&mut self) {
        self.leaf(NodeKind::Token(self.peek()));
    }

    fn affixes(&mut self) {
        while self.peek().is_affix() {
            self.bump();
        }
    }

    /// The next token, and the affixes after it.
    fn bump_with_affixes(&mut self) {
        self.bump();
        self.affixes();
    }

    /// The next token, which must be of `kind`: one of the `expected`, as an error names them.
    fn expect(&mut self, kind: TokenKind, expected: &[&str]) -> Parsed {
        if self.peek() == kind {
            self.bump();
            return Ok(());
        }
        let token = self.token();
        // Something missing at the end of a line is missing there, not on the next one.
        let span = if token.kind == TokenKind::EndOfFile || token.on_new_line {
            self.end_of_previous()
        } else {
            token.span
        };
        Err(error(self.unexpected(expected), span))
    }

    /// An error message for the next token, where one of the `expected` should be.
    fn unexpected(&self, expected: &[&str]) -> String {
        let found = match self.peek() {
            TokenKind::EndOfFile => "EOF",
            _ => self.token().span.text(self.source),
        };
        let mut message = format!("Unexpected token `{found}`.");
        if !expected.is_empty() {
            let expected: Vec<_> = expected.iter().map(|name| format!("`{name}`")).collect();
            message += &format!(" Expected {}.", expected.join(" or "));
        }
        message
    }

    /// An error at the next token.
    fn error_here(&self, message: impl Into<String>) -> SyntaxError {
        error(message, self.token().span)
    }

    /// The last character of the token before this one.
    fn end_of_previous(&self) -> Span {
        let previous = self.tokens[self.cursor.saturating_sub(1)].span;
        let length = previous
            .text(self.source)
            .chars()
            .next_back()
            .map_or(0, char::len_utf8);
        Span {
            start: previous.end - length,
            first_line: previous.last_line,
            ..previous
        }
    }

    /// Runs `parse` a level deeper, unless that is too deep.
    fn nested(&mut self, parse: impl FnOnce(&mut Self) -> Parsed) -> Parsed {
        if self.nesting == MAX_NESTING {
            return Err(self.error_here(TOO_DEEP));
        }
        self.nesting += 1;
        let result = parse(self);
        self.nesting -= 1;
        result
    }

    /// Items separated by commas, up to but not including `end`.
    ///
    /// A trailing comma is left out of the tree, since whether to write one is up to the printer.
    fn items(&mut self, end: TokenKind, item: impl Fn(&mut Self) -> Parsed) -> Parsed {
        loop {
            item(self)?;
            self.affixes();
            if self.peek() != TokenKind::Comma {
                return Ok(());
            }
            self.bump();
            if self.peek_ahead() == end {
                self.finished.pop();
                self.affixes();
                return Ok(());
            }
            self.affixes();
        }
    }

    /// [`Self::items`] as a node of `kind` from `start`, then `end`, which errors call `name`.
    fn list(
        &mut self,
        start: usize,
        kind: NodeKind,
        (end, name): (TokenKind, &str),
        item: impl Fn(&mut Self) -> Parsed,
    ) -> Parsed {
        self.items(end, item)?;
        self.close(start, kind);
        self.expect(end, &[",", name])
    }

    fn identifier(&mut self) -> Parsed {
        if self.peek() == TokenKind::Identifier {
            self.leaf(NodeKind::Identifier);
            Ok(())
        } else if self.peek().is_keyword() {
            Err(self.keyword_not_allowed())
        } else {
            Err(self.error_here(self.unexpected(&["identifier"])))
        }
    }

    fn keyword_not_allowed(&self) -> SyntaxError {
        self.error_here(format!(
            "Keyword `{}` is not allowed here.\n\nIf you must use this name as identifier, enclose \
             it in backticks.",
            self.token().span.text(self.source)
        ))
    }

    fn qualified_identifier(&mut self) -> Parsed {
        let start = self.open();
        self.identifier()?;
        while self.peek_ahead() == TokenKind::Dot {
            self.affixes();
            self.bump_with_affixes();
            self.identifier()?;
        }
        self.close(start, NodeKind::QualifiedIdentifier);
        Ok(())
    }
}

/// How tightly an operator binds, and whether a chain of it groups to the left.
fn precedence(operator: TokenKind) -> Option<(u8, bool)> {
    use TokenKind as T;

    Some(match operator {
        T::Coalesce => (1, false),
        T::Pipe => (2, true),
        T::Or => (3, true),
        T::And => (4, true),
        T::Equal | T::NotEqual => (5, true),
        T::Is | T::As => (6, true),
        T::Less | T::Greater | T::LessEqual | T::GreaterEqual => (7, true),
        T::Plus | T::Minus => (8, true),
        T::Star | T::Slash | T::IntDivide | T::Percent => (9, true),
        T::Power => (10, false),
        T::NonNull => (16, true),
        T::LBracket => (18, true),
        T::Dot | T::QuestionDot => (20, true),
        _ => return None,
    })
}
