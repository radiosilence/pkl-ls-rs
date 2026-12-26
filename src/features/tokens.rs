//! What each name is, for an editor to colour it by.

use std::ops::Range;

use lsp_types::{SemanticToken, SemanticTokenModifier, SemanticTokenType, SemanticTokensLegend};

use super::Request;
use crate::{
    analysis::Element,
    syntax::{DocComment, Kind, Node},
};

/// The kinds of token there are, as `u32` an index into [`legend`]'s.
#[derive(Clone, Copy)]
enum Token {
    Namespace,
    Class,
    Type,
    TypeParameter,
    Parameter,
    Property,
    Function,
    Method,
    Decorator,
}

const TYPES: [SemanticTokenType; 9] = [
    SemanticTokenType::NAMESPACE,
    SemanticTokenType::CLASS,
    SemanticTokenType::TYPE,
    SemanticTokenType::TYPE_PARAMETER,
    SemanticTokenType::PARAMETER,
    SemanticTokenType::PROPERTY,
    SemanticTokenType::FUNCTION,
    SemanticTokenType::METHOD,
    SemanticTokenType::DECORATOR,
];

/// Bits that stand for the modifiers of [`MODIFIERS`], in its order.
mod modifier {
    pub const DECLARATION: u32 = 1;
    pub const READONLY: u32 = 1 << 1;
    pub const DEPRECATED: u32 = 1 << 2;
    pub const DEFAULT_LIBRARY: u32 = 1 << 3;
    pub const DOCUMENTATION: u32 = 1 << 4;
}

const MODIFIERS: [SemanticTokenModifier; 5] = [
    SemanticTokenModifier::DECLARATION,
    SemanticTokenModifier::READONLY,
    SemanticTokenModifier::DEPRECATED,
    SemanticTokenModifier::DEFAULT_LIBRARY,
    SemanticTokenModifier::DOCUMENTATION,
];

/// What the numbers in the tokens stand for.
pub fn legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: TYPES.to_vec(),
        token_modifiers: MODIFIERS.to_vec(),
    }
}

impl<'a> Request<'a> {
    /// The names in the module, or in some part of it, in the order they are in.
    pub fn semantic_tokens(&self, range: Option<lsp_types::Range>) -> Vec<SemanticToken> {
        let range = match range {
            Some(range) => self.offset(range.start)..self.offset(range.end),
            None => 0..self.file.text().len(),
        };
        let mut tokens = Vec::new();
        self.file.module().walk(|node| {
            if node.end() <= range.start || range.end <= node.start() {
                return false;
            }
            match node.kind() {
                Kind::Identifier => {
                    let token = self.token(node);
                    tokens.extend(token.map(|(kind, bits)| (node.range(), kind, bits)));
                }
                Kind::DocComment => {
                    let doc = DocComment::of(node);
                    let links = doc.links().flat_map(|link| link.parts());
                    tokens.extend(
                        links.map(|(_, range)| (range, Token::Property, modifier::DOCUMENTATION)),
                    );
                }
                _ => {}
            }
            true
        });
        self.encode(&tokens)
    }

    fn token(&self, name: Node<'a>) -> Option<(Token, u32)> {
        let parent = name.parent()?;
        let annotation = parent
            .parent()
            .and_then(Node::parent)
            .is_some_and(|it| it.is(Kind::Annotation));
        let (definition, is_reference) = match self.analysis.named(name)? {
            Element::Node(definition) => (definition, false),
            Element::Referenced(referenced) => (*referenced.properties.first()?, true),
        };
        let kind = match definition.kind() {
            Kind::Module | Kind::Import => Token::Namespace,
            Kind::Class | Kind::TypeAlias if annotation => Token::Decorator,
            Kind::Class => Token::Class,
            Kind::TypeAlias => Token::Type,
            Kind::TypeParameter => Token::TypeParameter,
            Kind::Parameter => Token::Parameter,
            kind if kind.is_property() => Token::Property,
            kind if kind.is_method() => match definition.owner() {
                Some(owner) if owner.is(Kind::Class) => Token::Method,
                _ => Token::Function,
            },
            _ => return None,
        };
        let mut bits = 0;
        if definition.identifier() == Some(name) {
            bits |= modifier::DECLARATION;
        }
        if definition.kind().is_property() && (definition.is_fixed_or_const() || is_reference) {
            bits |= modifier::READONLY;
        }
        if self.analysis.deprecation(definition).is_some() {
            bits |= modifier::DEPRECATED;
        }
        if self.analysis.file(definition).is_stdlib() {
            bits |= modifier::DEFAULT_LIBRARY;
        }
        Some((kind, bits))
    }

    /// Each token by how far it is from the one before.
    fn encode(&self, tokens: &[(Range<usize>, Token, u32)]) -> Vec<SemanticToken> {
        let mut last = lsp_types::Position::default();
        let encoded = tokens.iter().map(|(range, kind, bits)| {
            let range = self.range(self.file, range.clone());
            let delta_line = range.start.line - last.line;
            let delta_start = if delta_line == 0 {
                range.start.character - last.character
            } else {
                range.start.character
            };
            last = range.start;
            SemanticToken {
                delta_line,
                delta_start,
                // A name is on one line.
                length: range.end.character.saturating_sub(range.start.character),
                token_type: *kind as u32,
                token_modifiers_bitset: *bits,
            }
        });
        encoded.collect()
    }
}
