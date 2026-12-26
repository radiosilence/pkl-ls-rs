//! Modules and what they declare: imports, classes, type aliases, properties and methods.
//!
//! The doc comment, annotations and modifiers before a declaration are parsed before it is known
//! what they belong to, so each declaration here is given the height of the stack where they
//! start.

use super::{NodeKind, Parsed, Parser, SyntaxError, TokenKind as T, error};

impl Parser<'_> {
    pub(super) fn module(&mut self) -> Parsed {
        let module = self.open();
        if self.peek() == T::EndOfFile {
            // A node needs something in it to have a place; the end of the file will do.
            self.leaf(NodeKind::Module);
            return Ok(());
        }
        if self.peek() == T::Shebang {
            self.bump();
        }
        self.affixes();

        let mut member = self.open();
        self.member_header()?;
        if self.is_module_declaration() {
            self.module_declaration(member)?;
            self.affixes();
            member = self.open();
        }
        let mut has_header = self.open() > member;
        if self.peek_is_import() {
            if has_header {
                return Err(self.no_header_allowed("Imports"));
            }
            self.import_list()?;
            self.affixes();
        }
        while has_header || self.peek() != T::EndOfFile {
            if !has_header {
                member = self.open();
                self.member_header()?;
            }
            has_header = false;
            self.module_member(member)?;
            self.affixes();
        }
        self.close(module, NodeKind::Module);
        Ok(())
    }

    /// Whether what follows any modifiers makes this the declaration of the module itself.
    fn is_module_declaration(&self) -> bool {
        let next = self.tokens[self.cursor..]
            .iter()
            .find(|token| !token.kind.is_affix() && !token.kind.is_modifier());
        next.is_some_and(|token| matches!(token.kind, T::Module | T::Amends | T::Extends))
    }

    fn peek_is_import(&self) -> bool {
        matches!(self.peek(), T::Import | T::ImportStar)
    }

    fn no_header_allowed(&self, name: &str) -> SyntaxError {
        self.error_here(format!(
            "{name} cannot have doc comments, annotations or modifiers."
        ))
    }

    fn module_declaration(&mut self, start: usize) -> Parsed {
        let definition = self.header_start(start);
        if self.peek() == T::Module {
            self.bump_with_affixes();
            self.qualified_identifier()?;
            self.close(definition, NodeKind::ModuleDefinition);
        } else if definition < self.open() {
            return Err(self.no_header_allowed("Amends or extends declaration"));
        }
        let clause_kind = match self.peek_ahead() {
            T::Amends => Some(NodeKind::AmendsClause),
            T::Extends => Some(NodeKind::ExtendsClause),
            _ => None,
        };
        if let Some(kind) = clause_kind {
            self.affixes();
            let clause = self.open();
            self.bump_with_affixes();
            self.string_constant(NodeKind::StringConstant)?;
            self.close(clause, kind);
        }
        self.close(start, NodeKind::ModuleDeclaration);
        Ok(())
    }

    fn import_list(&mut self) -> Parsed {
        let start = self.open();
        loop {
            self.import()?;
            // What is on the line of an import moves with it when imports are sorted.
            let line = self.end_of_previous().last_line;
            while self.peek().is_affix() && self.token().span.first_line == line {
                self.bump();
            }
            if !matches!(self.peek_ahead(), T::Import | T::ImportStar) {
                break;
            }
            self.affixes();
        }
        self.close(start, NodeKind::ImportList);
        Ok(())
    }

    fn import(&mut self) -> Parsed {
        let start = self.open();
        self.bump_with_affixes();
        self.string_constant(NodeKind::StringConstant)?;
        if self.peek_ahead() == T::As {
            self.affixes();
            let alias = self.open();
            self.bump_with_affixes();
            self.identifier()?;
            self.close(alias, NodeKind::ImportAlias);
        }
        self.close(start, NodeKind::Import);
        Ok(())
    }

    /// Everything that may precede a declaration, with the modifiers, if any, last and as one node.
    fn member_header(&mut self) -> Parsed {
        self.affixes();
        if self.peek() == T::DocComment {
            let doc = self.open();
            while self.peek_ahead() == T::DocComment {
                self.affixes();
                self.leaf(NodeKind::DocCommentLine);
            }
            self.close(doc, NodeKind::DocComment);
        }
        self.affixes();
        while self.peek() == T::At {
            self.annotation()?;
            self.affixes();
        }
        self.modifiers();
        Ok(())
    }

    /// Modifiers, if there are any, as one node.
    ///
    /// Sorting them leaves comments among them no place but before them all.
    pub(super) fn modifiers(&mut self) {
        let mut modifiers = Vec::new();
        while self.peek().is_modifier() {
            self.leaf(NodeKind::Modifier);
            modifiers.extend(self.finished.pop());
            self.affixes();
        }
        if !modifiers.is_empty() {
            let list = self.open();
            self.finished.extend(modifiers);
            self.close(list, NodeKind::ModifierList);
        }
    }

    /// Where the header of a declaration from `start` begins: at its modifiers if it has them.
    pub(super) fn header_start(&self, start: usize) -> usize {
        let has_modifiers = self.finished[start..]
            .last()
            .is_some_and(|node| node.kind == NodeKind::ModifierList);
        self.open() - usize::from(has_modifiers)
    }

    fn annotation(&mut self) -> Parsed {
        let start = self.open();
        self.bump();
        self.type_(None)?;
        if self.peek_ahead() == T::LBrace {
            self.affixes();
            self.object_body()?;
        }
        self.close(start, NodeKind::Annotation);
        Ok(())
    }

    fn module_member(&mut self, start: usize) -> Parsed {
        match self.peek() {
            T::Identifier => self.class_property(start),
            T::TypeAlias => self.type_alias(start),
            T::Class => self.class(start),
            T::Function => self.class_method(start),
            T::EndOfFile => Err(self.error_here("Unexpected end of file.")),
            T::DocComment => Err(self.error_here(
                "Dangling documentation comment.\n\nDocumentation comments must be attached to \
                 modules, classes, typealiases, methods, or properties.",
            )),
            kind if kind.is_keyword() => Err(self.keyword_not_allowed()),
            _ => Err(self.error_here(
                "Invalid token at position. Expected a class, typealias, method, or property.",
            )),
        }
    }

    fn type_alias(&mut self, start: usize) -> Parsed {
        let header = self.header_start(start);
        self.bump_with_affixes();
        self.identifier()?;
        self.affixes();
        if self.peek() == T::Less {
            self.type_parameter_list(true)?;
            self.affixes();
        }
        self.close(header, NodeKind::TypeAliasHeader);
        self.expect(T::Assign, &["="])?;
        let body = self.open();
        self.affixes();
        self.type_(None)?;
        self.close(body, NodeKind::TypeAliasBody);
        self.close(start, NodeKind::TypeAlias);
        Ok(())
    }

    fn class(&mut self, start: usize) -> Parsed {
        let header = self.header_start(start);
        self.bump_with_affixes();
        self.identifier()?;
        if self.peek_ahead() == T::Less {
            self.affixes();
            self.type_parameter_list(true)?;
        }
        if self.peek_ahead() == T::Extends {
            let extends = self.open();
            self.affixes();
            self.bump_with_affixes();
            self.type_(None)?;
            self.close(extends, NodeKind::ClassHeaderExtends);
        }
        self.close(header, NodeKind::ClassHeader);
        if self.peek_ahead() == T::LBrace {
            self.affixes();
            self.class_body()?;
        }
        self.close(start, NodeKind::Class);
        Ok(())
    }

    fn class_body(&mut self) -> Parsed {
        let start = self.open();
        self.bump();
        let elements = self.open();
        self.affixes();
        let mut is_empty = true;
        while !matches!(self.peek(), T::RBrace | T::EndOfFile) {
            is_empty = false;
            let member = self.open();
            self.member_header()?;
            if self.peek() == T::Function {
                self.class_method(member)?;
            } else {
                self.class_property(member)?;
            }
            self.affixes();
        }
        if self.peek() == T::EndOfFile {
            return Err(self.missing_brace());
        }
        if !is_empty {
            self.close(elements, NodeKind::ClassBodyElements);
        }
        self.bump();
        self.close(start, NodeKind::ClassBody);
        Ok(())
    }

    pub(super) fn missing_brace(&self) -> SyntaxError {
        error("Missing `}` delimiter.", self.end_of_previous())
    }

    fn class_property(&mut self, start: usize) -> Parsed {
        let header = self.header_start(start);
        self.property_header(header)?;
        let is_typed = self.peek_ahead() == T::Colon;
        if is_typed {
            self.affixes();
            self.type_annotation()?;
        }
        match self.peek_ahead() {
            T::Assign => {
                self.affixes();
                self.bump();
                self.body(NodeKind::PropertyBody, None)?;
            }
            T::LBrace if is_typed => {
                return Err(self.error_here(
                    "Properties with type annotations cannot have object bodies.\n\nTo define \
                     both a type annotation and an object body, try using assignment instead.\n\
                     For example: `obj: Bird = new { ... }`.",
                ));
            }
            T::LBrace => self.object_bodies()?,
            _ => {}
        }
        self.close(start, NodeKind::Property);
        Ok(())
    }

    /// The name of a property, whose modifiers are from `start`.
    pub(super) fn property_header(&mut self, start: usize) -> Parsed {
        self.identifier()?;
        self.close(start, NodeKind::PropertyHeaderBegin);
        self.close(start, NodeKind::PropertyHeader);
        Ok(())
    }

    /// What a property or method is assigned, as a node of `kind`. `expected` is what an error may
    /// say would do instead.
    pub(super) fn body(&mut self, kind: NodeKind, expected: Option<&str>) -> Parsed {
        let start = self.open();
        self.affixes();
        self.expression(expected)?;
        self.close(start, kind);
        Ok(())
    }

    fn class_method(&mut self, start: usize) -> Parsed {
        self.method_signature(start)?;
        if self.peek_ahead() == T::Assign {
            self.affixes();
            self.bump();
            self.body(NodeKind::MethodBody, None)?;
        }
        self.close(start, NodeKind::Method);
        Ok(())
    }

    /// Everything of a method up to its `=`.
    pub(super) fn method_signature(&mut self, start: usize) -> Parsed {
        let header = self.header_start(start);
        self.expect(T::Function, &["function"])?;
        self.affixes();
        self.identifier()?;
        self.close(header, NodeKind::MethodHeader);
        self.affixes();
        if self.peek() == T::Less {
            self.type_parameter_list(false)?;
            self.affixes();
        }
        self.parameter_list(false)?;
        if self.peek_ahead() == T::Colon {
            self.affixes();
            self.type_annotation()?;
        }
        Ok(())
    }
}
