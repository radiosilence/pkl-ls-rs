//! Types, and the lists of parameters and arguments they take.

use super::{NodeKind, Parsed, Parser, TokenKind as T, error};

impl Parser<'_> {
    /// A type. `expected` is what an error may say would do in its place.
    pub(super) fn type_(&mut self, expected: Option<&str>) -> Parsed {
        self.nested(|parser| parser.type_here(expected))
    }

    fn type_here(&mut self, expected: Option<&str>) -> Parsed {
        let start = self.open();
        let mut has_default = self.peek() == T::Star;
        if has_default {
            self.bump_with_affixes();
        }
        self.type_atom(expected)?;
        if self.peek_ahead() != T::Union {
            if has_default {
                let marked = self.finished[start].span.to(self.end_of_previous());
                return Err(error(
                    "Only type unions can have a default marker (*).",
                    marked,
                ));
            }
            return Ok(());
        }
        while self.peek_ahead() == T::Union {
            self.affixes();
            self.bump_with_affixes();
            if self.peek() == T::Star {
                if has_default {
                    return Err(
                        self.error_here("A type union cannot have more than one default type.")
                    );
                }
                has_default = true;
                self.bump_with_affixes();
            }
            self.type_atom(expected)?;
        }
        self.close(start, NodeKind::UnionType);
        Ok(())
    }

    fn type_atom(&mut self, expected: Option<&str>) -> Parsed {
        let start = self.open();
        match self.peek() {
            T::Unknown | T::Nothing | T::Module | T::This => self.leaf(NodeKind::KeywordType),
            T::LParen => {
                if self.parenthesized_type(expected)? {
                    // What follows a function type belongs to the type it returns.
                    return Ok(());
                }
            }
            T::Identifier => {
                self.qualified_identifier()?;
                if self.peek_ahead() == T::Less {
                    self.affixes();
                    self.type_argument_list()?;
                }
                self.close(start, NodeKind::DeclaredType);
            }
            T::StringStart => self.string_constant(NodeKind::StringLiteralType)?,
            _ => {
                let mut message = self.unexpected(&[]) + " Expected a type";
                if let Some(expected) = expected {
                    message += &format!(" or `{expected}`");
                }
                return Err(self.error_here(message + "."));
            }
        }
        self.type_suffixes(start)
    }

    /// The question marks and constraints of the type at `start`.
    fn type_suffixes(&mut self, start: usize) -> Parsed {
        loop {
            if self.peek_ahead() == T::Question {
                self.affixes();
                self.bump();
                self.close(start, NodeKind::NullableType);
            } else if self.ahead().opens_on_same_line(T::LParen) {
                self.affixes();
                let constraint = self.open();
                self.bump();
                let elements = self.open();
                self.affixes();
                self.list(
                    elements,
                    NodeKind::ConstrainedTypeElements,
                    (T::RParen, ")"),
                    |parser| parser.expression(Some(")")),
                )?;
                self.close(constraint, NodeKind::ConstrainedTypeConstraint);
                self.close(start, NodeKind::ConstrainedType);
            } else {
                return Ok(());
            }
        }
    }

    /// Types in parentheses, or the function type they are the parameters of. Returns whether it
    /// is the latter.
    fn parenthesized_type(&mut self, expected: Option<&str>) -> Parsed<bool> {
        let start = self.open();
        self.bump();
        let elements = self.open();
        self.affixes();
        let mut count = 0;
        if self.peek() == T::RParen {
            self.bump();
        } else {
            self.items(T::RParen, |parser| parser.type_(Some(")")))?;
            count = self.finished[elements..]
                .iter()
                .filter(|node| node.is(T::Comma))
                .count()
                + 1;
            self.close(elements, NodeKind::ParenthesizedTypeElements);
            self.expect(T::RParen, &[",", ")"])?;
        }
        // `pkl format` lets two types without an arrow pass, and leaves refusing them to Pkl.
        if count <= 2 && self.peek_ahead() != T::Arrow {
            self.close(start, NodeKind::ParenthesizedType);
            return Ok(false);
        }
        self.close(start, NodeKind::FunctionTypeParameters);
        self.affixes();
        self.expect(T::Arrow, &["->"])?;
        self.affixes();
        self.type_(expected)?;
        self.close(start, NodeKind::FunctionType);
        Ok(true)
    }

    pub(super) fn type_annotation(&mut self) -> Parsed {
        let start = self.open();
        self.expect(T::Colon, &[":"])?;
        self.affixes();
        self.type_(None)?;
        self.close(start, NodeKind::TypeAnnotation);
        Ok(())
    }

    pub(super) fn type_argument_list(&mut self) -> Parsed {
        let start = self.open();
        self.expect(T::Less, &["<"])?;
        self.affixes();
        let elements = self.open();
        self.list(
            elements,
            NodeKind::TypeArgumentListElements,
            (T::Greater, ">"),
            |parser| parser.type_(Some(">")),
        )?;
        self.close(start, NodeKind::TypeArgumentList);
        Ok(())
    }

    /// `allows_variance` is whether `in` and `out` may be written, as they may not on a method.
    pub(super) fn type_parameter_list(&mut self, allows_variance: bool) -> Parsed {
        let start = self.open();
        self.expect(T::Less, &["<"])?;
        self.affixes();
        let elements = self.open();
        self.list(
            elements,
            NodeKind::TypeParameterListElements,
            (T::Greater, ">"),
            |parser| parser.type_parameter(allows_variance),
        )?;
        self.close(start, NodeKind::TypeParameterList);
        Ok(())
    }

    fn type_parameter(&mut self, allows_variance: bool) -> Parsed {
        let start = self.open();
        if matches!(self.peek(), T::In | T::Out) {
            if !allows_variance {
                return Err(self.error_here(
                    "Variance modifiers may only be applied to type parameters on classes or \
                     typealiases.",
                ));
            }
            self.bump_with_affixes();
        }
        self.identifier()?;
        self.close(start, NodeKind::TypeParameter);
        Ok(())
    }
}
