//! The two places where Pkl's grammar needs more than a token of lookahead: the parameters of an
//! object body look like its first property, and type arguments look like comparisons.
//!
//! Both are parsed to find out. What was learnt is kept by token, or else looking ahead inside
//! lookahead would double the work at every level of nesting.

use super::{Parsed, Parser, Token, TokenKind as T};

/// How many tokens may be parsed only to be parsed again, the same as Pkl allows. Reading them
/// takes a fraction of a second.
const MAX_SPECULATED_TOKENS: usize = 5_000_000;

struct Checkpoint {
    cursor: usize,
    nodes: usize,
    finished: usize,
}

impl Parser<'_> {
    fn checkpoint(&self) -> Parsed<Checkpoint> {
        if self.speculated_tokens > MAX_SPECULATED_TOKENS {
            return Err(self.error_here("Too much backtracking occurred during parsing."));
        }
        Ok(Checkpoint {
            cursor: self.cursor,
            nodes: self.nodes.len(),
            finished: self.finished.len(),
        })
    }

    fn rewind(&mut self, to: &Checkpoint) {
        self.speculated_tokens += self.cursor - to.cursor;
        self.cursor = to.cursor;
        self.nodes.truncate(to.nodes);
        self.finished.truncate(to.finished);
    }

    /// Whether an object body, whose brace is consumed, starts with parameters.
    pub(super) fn has_object_parameters(&mut self) -> Parsed<bool> {
        let name = self.past_affixes(self.cursor);
        match self.tokens[name].kind {
            T::Underscore => return Ok(true),
            T::Identifier => {}
            _ => return Ok(false),
        }
        let after = self.past_affixes(name + 1);
        match self.tokens[after].kind {
            T::Comma | T::Arrow => return Ok(true),
            T::Colon => {}
            _ => return Ok(false),
        }
        if let Some(&known) = self.speculated.get(&name) {
            return Ok(known);
        }
        let start = self.checkpoint()?;
        self.cursor = self.past_affixes(after + 1);
        let parsed = self.type_(None);
        let found = matches!(self.peek_ahead(), T::Comma | T::Arrow);
        self.rewind(&start);
        parsed?;
        self.speculated.insert(name, found);
        Ok(found)
    }

    /// Parses a type argument list, if there is one with an argument list after it.
    pub(super) fn try_type_arguments(&mut self) -> Parsed<bool> {
        let less = self.past_affixes(self.cursor);
        if !self.ahead().opens_on_same_line(T::Less)
            || self.speculated.contains_key(&less)
            || !self.may_open_type_arguments(less)
        {
            return Ok(false);
        }
        let start = self.checkpoint()?;
        self.affixes();
        let found = self.type_argument_list().is_ok() && self.ahead().opens_on_same_line(T::LParen);
        if !found {
            self.rewind(&start);
            self.speculated.insert(less, false);
        }
        Ok(found)
    }

    fn may_open_type_arguments(&mut self, less: usize) -> bool {
        self.type_argument_candidates
            .get_or_insert_with(|| type_argument_candidates(&self.tokens))
            .binary_search(&less)
            .is_ok()
    }
}

/// The index of every `<` with a matching `>` that a `(` follows, in order.
///
/// One look over the file spares parsing a type after every comparison in it.
fn type_argument_candidates(tokens: &[Token]) -> Vec<usize> {
    let mut candidates = Vec::new();
    // Each `<` that is open, by index, and `None` for each bracket that is.
    let mut open: Vec<Option<usize>> = Vec::new();
    let mut just_closed = None;
    for (index, token) in tokens.iter().enumerate() {
        if token.kind.is_affix() {
            continue;
        }
        if let Some(less) = just_closed.take()
            && token.kind == T::LParen
        {
            candidates.push(less);
        }
        match token.kind {
            T::Less => open.push(Some(index)),
            T::Greater => just_closed = open.pop_if(|less| less.is_some()).flatten(),
            T::LParen | T::LBracket | T::LBrace | T::InterpolationStart => open.push(None),
            // Any `<` still open inside the brackets was a comparison.
            T::RParen | T::RBracket | T::RBrace => while open.pop().flatten().is_some() {},
            _ => {}
        }
    }
    candidates.sort_unstable();
    candidates
}
