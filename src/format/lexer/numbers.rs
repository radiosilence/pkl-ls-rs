//! Number literals.

use super::{Lexed, Lexer, TokenKind};

const MISPLACED_SEPARATOR: &str = "Unexpected separator character.\n\nThe separator character \
    (`_`) cannot follow `0x`, `0b`, `.`, `e`, or 'E' in a number literal.";

impl Lexer<'_> {
    /// The rest of a number whose `first` character, a digit or a point before one, is consumed.
    pub(super) fn number(&mut self, first: char) -> Lexed {
        if first == '0' {
            let radix = match self.peek() {
                Some('x' | 'X') => Some((16, "hexadecimal number")),
                Some('o' | 'O') => Some((8, "octal number")),
                Some('b' | 'B') => Some((2, "binary number")),
                _ => None,
            };
            if let Some((radix, name)) = radix {
                self.bump();
                self.digits(radix, name)?;
                return Ok(TokenKind::Int);
            }
        }

        let mut kind = TokenKind::Int;
        if first == '.' {
            self.digits(10, "number")?;
            kind = TokenKind::Float;
        } else {
            self.eat_while(|c| c.is_ascii_digit() || c == '_');
            // A point that no digit follows is a member access: `1.isOdd`.
            let mut ahead = self.rest().chars();
            if ahead.next() == Some('.')
                && ahead.next().is_some_and(|c| c.is_ascii_digit() || c == '_')
            {
                self.bump();
                self.digits(10, "number")?;
                kind = TokenKind::Float;
            }
        }
        if self.eat('e') || self.eat('E') {
            if !self.eat('+') {
                self.eat('-');
            }
            self.digits(10, "number")?;
            kind = TokenKind::Float;
        }
        Ok(kind)
    }

    fn digits(&mut self, radix: u32, name: &str) -> Result<(), String> {
        match self.peek() {
            Some('_') => Err(MISPLACED_SEPARATOR.to_owned()),
            Some(c) if c.is_digit(radix) => {
                self.eat_while(|c| c.is_digit(radix) || c == '_');
                Ok(())
            }
            _ => Err(self.unexpected(name)),
        }
    }
}
