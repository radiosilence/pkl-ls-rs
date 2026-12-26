//! What a module, or a whole workspace, defines.

use lsp_types::{DocumentSymbol, Location, SymbolInformation, SymbolKind, SymbolTag};

use super::{Client, MAX_NESTING, Request, name_range};
use crate::{
    analysis::Analysis,
    render,
    syntax::{Kind, Node},
    workspace::{File, Workspace},
};

/// How many symbols a search of the workspace finds at most.
const MAX_SYMBOLS: usize = 512;

impl<'a> Request<'a> {
    pub fn document_symbols(&self) -> Vec<DocumentSymbol> {
        self.symbols_in(self.file.module(), 0)
    }

    fn symbols_in(&self, owner: Node<'a>, depth: usize) -> Vec<DocumentSymbol> {
        if depth == MAX_NESTING {
            return Vec::new();
        }
        let mut symbols = Vec::new();
        let mut elements = 0;
        for member in owner.children() {
            match member.kind() {
                Kind::ClassBody => symbols.extend(self.symbols_in(member, depth)),
                // What a generator makes are members of the object around it.
                Kind::ForGenerator | Kind::WhenGenerator => {
                    let bodies = member.object_bodies();
                    symbols.extend(bodies.flat_map(|body| self.symbols_in(body, depth)));
                }
                Kind::ObjectElement => {
                    let children = self.symbols_in_value(member, depth + 1);
                    // The outline of a list of plain values is no shorter than the list.
                    if !children.is_empty() {
                        let name = format!("[{elements}]");
                        symbols.push(self.symbol(member, name, children));
                    }
                    elements += 1;
                }
                Kind::ObjectEntry => {
                    if let Some(key) = member.key().filter(|key| !key.text().is_empty()) {
                        let children = self.symbols_in_value(member, depth + 1);
                        symbols.push(self.symbol(member, on_one_line(key), children));
                    }
                }
                kind if kind.is_property() || kind.is_method() || kind.is_type_def() => {
                    // What is not named yet has an empty name, for which editors refuse the outline.
                    if let Some(name) = member.name().filter(|name| !name.is_empty()) {
                        let children = if kind.is_type_def() {
                            self.symbols_in(member, depth + 1)
                        } else {
                            self.symbols_in_value(member, depth + 1)
                        };
                        symbols.push(self.symbol(member, name.to_owned(), children));
                    }
                }
                _ => {}
            }
        }
        symbols
    }

    /// The members of the objects that a member is given, whether or not with `new`.
    fn symbols_in_value(&self, member: Node<'a>, depth: usize) -> Vec<DocumentSymbol> {
        let bodies = member.object_bodies();
        let value = member
            .value()
            .filter(|value| matches!(value.kind(), Kind::NewExpr | Kind::AmendExpr));
        let of_value = value.into_iter().flat_map(Node::object_bodies);
        bodies
            .chain(of_value)
            .flat_map(|body| self.symbols_in(body, depth))
            .collect()
    }

    #[expect(deprecated, reason = "the field has to be given")]
    fn symbol(
        &self,
        definition: Node<'a>,
        name: String,
        children: Vec<DocumentSymbol>,
    ) -> DocumentSymbol {
        let selection = match definition.kind() {
            Kind::ObjectEntry => definition.key().unwrap_or(definition).range(),
            _ => name_range(definition),
        };
        let kind = definition.kind();
        let detail = if kind.is_method() {
            let result = definition.declared_type();
            let result = result.map(|ty| format!(": {}", render::ty(Some(ty))));
            Some(render::parameters(definition) + &result.unwrap_or_default())
        } else {
            let value = definition.value().filter(|value| value.is(Kind::NewExpr));
            let ty = definition
                .declared_type()
                .or_else(|| value.and_then(Node::type_child));
            ty.map(|ty| render::ty(Some(ty)))
        };
        DocumentSymbol {
            name,
            detail,
            kind: symbol_kind(definition),
            tags: self
                .analysis
                .deprecation(definition)
                .map(|_| vec![SymbolTag::DEPRECATED]),
            deprecated: None,
            range: self.range(self.file, definition.range()),
            selection_range: self.range(self.file, selection),
            children: (!children.is_empty()).then_some(children),
        }
    }
}

/// What the modules of a workspace define, other than in objects, whose name has the characters of
/// `query` in it in that order.
#[expect(deprecated, reason = "the field has to be given")]
pub fn workspace_symbols(
    workspace: &Workspace,
    client: &Client,
    files: &[&File],
    query: &str,
) -> Vec<SymbolInformation> {
    let mut symbols = Vec::new();
    for file in files {
        let Some(uri) = client.url(file) else {
            continue;
        };
        let analysis = Analysis::new(workspace, file);
        let module = file.module();
        let members = module.members().flat_map(|member| {
            let own = member.members().filter(move |_| member.is(Kind::Class));
            [member].into_iter().chain(own)
        });
        // A property that is only given a value is defined elsewhere.
        let members = members
            .filter(|member| !member.kind().is_property() || analysis.is_definition(*member));
        for definition in [module].into_iter().chain(members) {
            let (name, container) = if definition == module {
                (file.module_name(), None)
            } else {
                let Some(name) = definition.name().filter(|name| !name.is_empty()) else {
                    continue;
                };
                let owner = definition.owner().filter(|owner| owner.is(Kind::Class));
                let container = owner.and_then(Node::name).unwrap_or(file.module_name());
                (name, Some(container.to_owned()))
            };
            if !is_match(name, query) {
                continue;
            }
            symbols.push(SymbolInformation {
                name: name.to_owned(),
                kind: symbol_kind(definition),
                tags: analysis
                    .deprecation(definition)
                    .map(|_| vec![SymbolTag::DEPRECATED]),
                deprecated: None,
                location: Location::new(
                    uri.clone(),
                    file.range(name_range(definition), client.encoding),
                ),
                container_name: container,
            });
            if symbols.len() == MAX_SYMBOLS {
                return symbols;
            }
        }
    }
    symbols
}

/// Whether a name has all of some characters in it in their order. Only capitals match capitals.
fn is_match(name: &str, query: &str) -> bool {
    let mut rest = name.chars();
    query
        .chars()
        .filter(|char| !char.is_whitespace())
        .all(|wanted| {
            rest.any(|char| {
                char == wanted
                    || (wanted.is_lowercase() && char.to_lowercase().eq(wanted.to_lowercase()))
            })
        })
}

pub(super) fn symbol_kind(definition: Node<'_>) -> SymbolKind {
    match definition.kind() {
        Kind::Module => SymbolKind::MODULE,
        Kind::Class => SymbolKind::CLASS,
        Kind::TypeAlias => SymbolKind::INTERFACE,
        Kind::ObjectEntry => SymbolKind::KEY,
        Kind::ObjectElement => SymbolKind::OBJECT,
        kind if kind.is_method() => match definition.owner() {
            Some(owner) if owner.is(Kind::Module) => SymbolKind::FUNCTION,
            _ => SymbolKind::METHOD,
        },
        _ if definition.is_const() => SymbolKind::CONSTANT,
        _ => SymbolKind::PROPERTY,
    }
}

fn on_one_line(node: Node<'_>) -> String {
    node.text().split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::is_match;

    #[test]
    fn a_query_can_leave_characters_out() {
        assert!(is_match("BirdCage", "bdcg"));
        assert!(is_match("BirdCage", "BC"));
        assert!(is_match("BirdCage", ""));
        assert!(!is_match("birdcage", "BC"));
        assert!(!is_match("BirdCage", "cageb"));
    }
}
