//! Expressions, by precedence climbing.

use super::{NodeKind, Parsed, Parser, TokenKind as T, precedence};

/// What the operand of a unary minus or a logical not may contain: operators that bind tighter
/// than any between two operands.
const UNARY_MINUS_PRECEDENCE: u8 = 12;
const LOGICAL_NOT_PRECEDENCE: u8 = 11;

impl Parser<'_> {
    /// An expression. `expected` is what an error may say would do in its place.
    pub(super) fn expression(&mut self, expected: Option<&str>) -> Parsed {
        self.operation(expected, 1)
    }

    /// An expression of operators that bind at least as tightly as `minimum`.
    fn operation(&mut self, expected: Option<&str>, minimum: u8) -> Parsed {
        self.nested(|parser| parser.operation_here(expected, minimum))
    }

    fn operation_here(&mut self, expected: Option<&str>, minimum: u8) -> Parsed {
        let start = self.open();
        self.atom(expected)?;
        self.amendments(start)?;
        loop {
            let ahead = self.ahead();
            let operator = ahead.token.kind;
            let Some((binds, groups_left)) = precedence(operator) else {
                return Ok(());
            };
            // On a line of its own, `-` or `[` starts another member.
            let starts_member = matches!(operator, T::Minus | T::LBracket)
                && (ahead.after_semicolon
                    || self.finished[start].span.lines_to(ahead.token.span) > 0);
            if binds < minimum || starts_member {
                return Ok(());
            }
            self.affixes();
            self.leaf(NodeKind::Operator(operator));
            if operator == T::NonNull {
                self.close(start, NodeKind::NonNullExpr);
                continue;
            }
            self.affixes();
            let kind = match operator {
                T::LBracket => {
                    self.expression(Some("]"))?;
                    self.affixes();
                    self.expect(T::RBracket, &["]"])?;
                    NodeKind::SubscriptExpr
                }
                T::Dot | T::QuestionDot => {
                    self.unqualified_access()?;
                    NodeKind::QualifiedAccessExpr
                }
                T::Is | T::As => {
                    self.type_(None)?;
                    NodeKind::BinaryExpr(binds)
                }
                _ => {
                    self.operation(expected, binds + u8::from(groups_left))?;
                    NodeKind::BinaryExpr(binds)
                }
            };
            self.close(start, kind);
        }
    }

    /// Object bodies amending the expression at `start`.
    fn amendments(&mut self, start: usize) -> Parsed {
        while self.peek_ahead() == T::LBrace {
            let parent = self.finished[start];
            self.affixes();
            if !matches!(
                parent.kind,
                NodeKind::ParenthesizedExpr | NodeKind::AmendsExpr | NodeKind::NewExpr
            ) {
                return Err(self.error_here(format!(
                    "Unexpected token: `{{`.\n\nIf you meant to write an amends expression, wrap \
                     the parent in parentheses. Try: `({}) {{ ... }}`",
                    parent.span.text(self.source)
                )));
            }
            self.object_body()?;
            self.close(start, NodeKind::AmendsExpr);
        }
        Ok(())
    }

    fn atom(&mut self, expected: Option<&str>) -> Parsed {
        let start = self.open();
        match self.peek() {
            T::This | T::Outer | T::Module | T::Null | T::True | T::False | T::Int | T::Float => {
                self.leaf(NodeKind::LiteralExpr);
            }
            T::Throw => self.keyword_call(NodeKind::ThrowExpr)?,
            T::Trace => self.keyword_call(NodeKind::TraceExpr)?,
            T::Read | T::ReadStar | T::ReadQuestion => self.keyword_call(NodeKind::ReadExpr)?,
            T::Import | T::ImportStar => {
                self.bump_with_affixes();
                self.expect(T::LParen, &["("])?;
                self.affixes();
                self.string_constant(NodeKind::StringConstant)?;
                self.affixes();
                self.expect(T::RParen, &[")"])?;
                self.close(start, NodeKind::ImportExpr);
            }
            T::New => self.new_expression()?,
            T::Minus => {
                self.bump_with_affixes();
                self.operation(expected, UNARY_MINUS_PRECEDENCE)?;
                self.close(start, NodeKind::UnaryMinusExpr);
            }
            T::Not => {
                self.bump_with_affixes();
                self.operation(expected, LOGICAL_NOT_PRECEDENCE)?;
                self.close(start, NodeKind::LogicalNotExpr);
            }
            T::LParen if self.is_function_literal() => self.function_literal()?,
            T::LParen => {
                self.parenthesized(Some(")"))?;
                self.close(start, NodeKind::ParenthesizedExpr);
            }
            T::Super => self.super_expression()?,
            T::If => self.if_expression(expected)?,
            T::Let => self.let_expression()?,
            T::StringStart => self.string()?,
            T::MultilineStringStart => self.multiline_string()?,
            T::Identifier => self.unqualified_access()?,
            T::EndOfFile => {
                return Err(super::error(
                    "Unexpected end of file.",
                    self.end_of_previous(),
                ));
            }
            _ => return Err(self.error_here(self.unexpected(expected.as_slice()))),
        }
        Ok(())
    }

    /// An expression in parentheses, without a node of its own.
    fn parenthesized(&mut self, expected: Option<&str>) -> Parsed {
        self.expect(T::LParen, &["("])?;
        self.affixes();
        self.expression(expected)?;
        self.affixes();
        self.expect(T::RParen, &[")"])
    }

    /// A keyword that is called like a function: `throw("no")`.
    fn keyword_call(&mut self, kind: NodeKind) -> Parsed {
        let start = self.open();
        self.bump_with_affixes();
        self.parenthesized(Some(")"))?;
        self.close(start, kind);
        Ok(())
    }

    fn new_expression(&mut self) -> Parsed {
        let start = self.open();
        self.bump_with_affixes();
        if self.peek() == T::LBrace {
            self.close(start, NodeKind::NewHeader);
        } else {
            self.type_(Some("{"))?;
            self.close(start, NodeKind::NewHeader);
            self.affixes();
        }
        self.object_body()?;
        self.close(start, NodeKind::NewExpr);
        Ok(())
    }

    fn super_expression(&mut self) -> Parsed {
        let start = self.open();
        self.bump_with_affixes();
        if self.peek() == T::Dot {
            self.bump_with_affixes();
            self.access()?;
            self.close(start, NodeKind::SuperAccessExpr);
        } else {
            self.expect(T::LBracket, &["["])?;
            self.affixes();
            self.expression(None)?;
            self.affixes();
            self.expect(T::RBracket, &["]"])?;
            self.close(start, NodeKind::SuperSubscriptExpr);
        }
        Ok(())
    }

    fn if_expression(&mut self, expected: Option<&str>) -> Parsed {
        let start = self.open();
        self.bump_with_affixes();
        let condition = self.open();
        self.expect(T::LParen, &["("])?;
        let tested = self.open();
        self.affixes();
        self.expression(Some(")"))?;
        self.affixes();
        self.close(tested, NodeKind::IfConditionExpr);
        self.expect(T::RParen, &[")"])?;
        self.close(condition, NodeKind::IfCondition);
        self.close(start, NodeKind::IfHeader);

        let then = self.open();
        self.affixes();
        self.expression(Some("else"))?;
        self.affixes();
        self.close(then, NodeKind::IfThen);
        self.expect(T::Else, &["else"])?;
        self.body(NodeKind::IfElse, expected)?;
        self.close(start, NodeKind::IfExpr);
        Ok(())
    }

    fn let_expression(&mut self) -> Parsed {
        let start = self.open();
        self.bump_with_affixes();
        let definition = self.open();
        self.expect(T::LParen, &["("])?;
        let parameter = self.open();
        self.affixes();
        self.parameter()?;
        self.affixes();
        self.expect(T::Assign, &["="])?;
        self.affixes();
        self.expression(Some(")"))?;
        self.close(parameter, NodeKind::LetParameter);
        self.affixes();
        self.expect(T::RParen, &[")"])?;
        self.close(definition, NodeKind::LetParameterDefinition);
        self.affixes();
        self.expression(None)?;
        self.close(start, NodeKind::LetExpr);
        Ok(())
    }

    /// Whether the parenthesis ahead opens the parameters of a function and not an expression.
    fn is_function_literal(&self) -> bool {
        let first = self.past_affixes(self.cursor + 1);
        match self.tokens[first].kind {
            // `()` means nothing else, so the error should be that its arrow is missing.
            T::RParen | T::Underscore => true,
            T::Identifier => {
                let second = self.past_affixes(first + 1);
                match self.tokens[second].kind {
                    T::Comma | T::Colon => true,
                    T::RParen => self.tokens[self.past_affixes(second + 1)].kind == T::Arrow,
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn function_literal(&mut self) -> Parsed {
        let start = self.open();
        self.parameter_list(true)?;
        self.affixes();
        self.expect(T::Arrow, &["->"])?;
        self.body(NodeKind::FunctionLiteralBody, None)?;
        self.close(start, NodeKind::FunctionLiteralExpr);
        Ok(())
    }

    fn unqualified_access(&mut self) -> Parsed {
        let start = self.open();
        self.access()?;
        self.close(start, NodeKind::UnqualifiedAccessExpr);
        Ok(())
    }

    /// A name, and the arguments if it is called, without a node of their own.
    fn access(&mut self) -> Parsed {
        self.identifier()?;
        if self.try_type_arguments()? || self.ahead().opens_on_same_line(T::LParen) {
            self.affixes();
            self.argument_list()?;
        }
        Ok(())
    }

    fn argument_list(&mut self) -> Parsed {
        let start = self.open();
        self.bump();
        if self.peek_ahead() == T::RParen {
            self.affixes();
            self.bump();
        } else {
            let elements = self.open();
            self.affixes();
            self.list(
                elements,
                NodeKind::ArgumentListElements,
                (T::RParen, ")"),
                |parser| parser.expression(Some(")")),
            )?;
        }
        self.close(start, NodeKind::ArgumentList);
        Ok(())
    }

    /// `indents_first_comment` is whether a comment before the first parameter goes with it, as it
    /// does in a function but not in a method.
    pub(super) fn parameter_list(&mut self, indents_first_comment: bool) -> Parsed {
        let start = self.open();
        self.expect(T::LParen, &["("])?;
        if !indents_first_comment {
            self.affixes();
        }
        let elements = self.open();
        self.affixes();
        if self.peek() == T::RParen {
            self.bump();
        } else {
            self.list(
                elements,
                NodeKind::ParameterListElements,
                (T::RParen, ")"),
                Self::parameter,
            )?;
        }
        self.close(start, NodeKind::ParameterList);
        Ok(())
    }

    pub(super) fn parameter(&mut self) -> Parsed {
        let start = self.open();
        if self.peek() == T::Underscore {
            self.bump();
        } else {
            self.identifier()?;
            if self.peek_ahead() == T::Colon {
                self.affixes();
                self.type_annotation()?;
            }
        }
        self.close(start, NodeKind::Parameter);
        Ok(())
    }
}
