//! Object bodies, their members and generators.

use super::{NodeKind, Parsed, Parser, TokenKind as T, error};

impl Parser<'_> {
    pub(super) fn object_body(&mut self) -> Parsed {
        self.nested(Self::object_body_here)
    }

    fn object_body_here(&mut self) -> Parsed {
        let start = self.open();
        self.expect(T::LBrace, &["{"])?;
        if self.peek_ahead() == T::RBrace {
            self.affixes();
            self.bump();
            self.close(start, NodeKind::ObjectBody);
            return Ok(());
        }
        if self.has_object_parameters()? {
            let parameters = self.open();
            self.affixes();
            self.items(T::Arrow, Self::parameter)?;
            // The arrow belongs to the list, which wraps with it.
            self.expect(T::Arrow, &[",", "->"])?;
            self.close(parameters, NodeKind::ObjectParameterList);
            self.affixes();
        }
        let members = self.open();
        self.affixes();
        while self.peek() != T::RBrace {
            if self.peek() == T::EndOfFile {
                return Err(self.missing_brace());
            }
            self.object_member()?;
            self.affixes();
        }
        if self.open() > members {
            self.close(members, NodeKind::ObjectMembers);
        }
        self.bump();
        self.close(start, NodeKind::ObjectBody);
        Ok(())
    }

    /// One or more bodies, each amending what the one before it made.
    pub(super) fn object_bodies(&mut self) -> Parsed {
        while self.peek_ahead() == T::LBrace {
            self.affixes();
            self.object_body()?;
        }
        Ok(())
    }

    /// What a member is given: `= value`, or object bodies. `expected` is as in [`Self::body`].
    fn member_value(&mut self, expected: Option<&str>) -> Parsed {
        self.affixes();
        match self.peek() {
            T::Assign => {
                self.bump_with_affixes();
                self.expression(expected)
            }
            T::LBrace => self.object_bodies(),
            _ => Err(self.error_here(self.unexpected(&["{", "="]))),
        }
    }

    fn object_member(&mut self) -> Parsed {
        let start = self.open();
        match self.peek() {
            T::Identifier => {
                let after = self.tokens[self.past_affixes(self.cursor + 1)].kind;
                if matches!(after, T::LBrace | T::Colon | T::Assign) {
                    self.object_property(start)
                } else {
                    self.object_element(start)
                }
            }
            T::Function => self.object_method(start),
            T::LPredicate => self.member_predicate(start),
            T::LBracket => self.object_entry(start),
            T::Spread | T::QuestionSpread => {
                self.bump_with_affixes();
                self.expression(None)?;
                self.close(start, NodeKind::ObjectSpread);
                Ok(())
            }
            T::When => self.when_generator(start),
            T::For => self.for_generator(start),
            T::TypeAlias | T::Class => Err(self.missing_brace()),
            kind if kind.is_modifier() => {
                while self.peek().is_modifier() {
                    self.leaf(NodeKind::Modifier);
                    self.affixes();
                }
                self.close(start, NodeKind::ModifierList);
                if self.peek() == T::Function {
                    self.object_method(start)
                } else {
                    self.object_property(start)
                }
            }
            _ => self.object_element(start),
        }
    }

    fn object_element(&mut self, start: usize) -> Parsed {
        self.expression(None)?;
        self.close(start, NodeKind::ObjectElement);
        Ok(())
    }

    fn object_property(&mut self, start: usize) -> Parsed {
        self.property_header(start)?;
        self.affixes();
        let is_typed = self.peek() == T::Colon;
        if is_typed {
            self.type_annotation()?;
            self.affixes();
        }
        if is_typed || self.peek() == T::Assign {
            self.expect(T::Assign, &["="])?;
            self.body(NodeKind::PropertyBody, Some("}"))?;
        } else {
            self.member_value(None)?;
        }
        self.close(start, NodeKind::Property);
        Ok(())
    }

    fn object_method(&mut self, start: usize) -> Parsed {
        self.method_signature(start)?;
        self.affixes();
        self.expect(T::Assign, &["="])?;
        self.body(NodeKind::MethodBody, None)?;
        self.close(start, NodeKind::Method);
        Ok(())
    }

    fn member_predicate(&mut self, start: usize) -> Parsed {
        self.bump_with_affixes();
        self.expression(None)?;
        self.affixes();
        let first = self.token().span;
        self.expect(T::RBracket, &["]]"])?;
        let second = self.token().span;
        self.expect(T::RBracket, &["]]"])?;
        if first.end != second.start {
            let found = first.to(second).text(self.source);
            return Err(error(
                format!("Unexpected token `{found}`. Expected `]]`."),
                first,
            ));
        }
        self.close(start, NodeKind::MemberPredicateHeader);
        self.member_value(Some("}"))?;
        self.close(start, NodeKind::MemberPredicate);
        Ok(())
    }

    fn object_entry(&mut self, start: usize) -> Parsed {
        self.bump_with_affixes();
        self.expression(None)?;
        self.affixes();
        self.expect(T::RBracket, &["]"])?;
        self.close(start, NodeKind::ObjectEntryHeader);
        self.member_value(None)?;
        self.close(start, NodeKind::ObjectEntry);
        Ok(())
    }

    fn when_generator(&mut self, start: usize) -> Parsed {
        self.bump_with_affixes();
        let header = self.open();
        self.expect(T::LParen, &["("])?;
        self.affixes();
        self.expression(None)?;
        self.affixes();
        self.expect(T::RParen, &[")"])?;
        self.close(header, NodeKind::WhenGeneratorHeader);
        self.affixes();
        self.object_body()?;
        if self.peek_ahead() == T::Else {
            self.affixes();
            self.bump_with_affixes();
            self.object_body()?;
        }
        self.close(start, NodeKind::WhenGenerator);
        Ok(())
    }

    fn for_generator(&mut self, start: usize) -> Parsed {
        self.bump_with_affixes();
        let header = self.open();
        self.expect(T::LParen, &["("])?;
        let definition = self.open();
        self.affixes();
        self.parameter()?;
        self.affixes();
        if self.peek() == T::Comma {
            self.bump_with_affixes();
            self.parameter()?;
            self.affixes();
        }
        self.expect(T::In, &["in"])?;
        self.close(definition, NodeKind::ForGeneratorDefinitionHeader);
        self.affixes();
        self.expression(None)?;
        self.affixes();
        self.close(definition, NodeKind::ForGeneratorDefinition);
        self.expect(T::RParen, &[")"])?;
        self.close(header, NodeKind::ForGeneratorHeader);
        self.affixes();
        self.object_body()?;
        self.close(start, NodeKind::ForGenerator);
        Ok(())
    }
}
