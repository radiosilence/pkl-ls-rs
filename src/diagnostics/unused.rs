//! Definitions that nothing uses, where nothing outside of the module could.

use rustc_hash::FxHashSet;

use super::{Checker, Fix};
use crate::{
    analysis::Analysis,
    edit::Edit,
    syntax::{DocComment, Kind, Node, unescape_identifier},
};

impl<'a> Checker<'_, 'a> {
    pub(super) fn check_unused(&mut self) {
        let used = used_definitions(self.analysis, self.module);
        let unused = self.module.subtree().filter(|node| {
            let is_local = match node.kind() {
                Kind::Import | Kind::Parameter | Kind::TypeParameter => true,
                kind if kind.is_module_member() || kind.is_property() || kind.is_method() => {
                    node.is_local()
                }
                _ => false,
            };
            is_local && !used.contains(node)
        });
        let unused: Vec<_> = unused.collect();
        let imports: Vec<_> = unused
            .iter()
            .copied()
            .filter(|node| node.is(Kind::Import))
            .collect();
        for definition in unused {
            if definition.is(Kind::Import) {
                let edits = remove_imports(&imports);
                self.unnecessary(definition, "Unused import").fix(Fix::edit(
                    "Remove unused imports",
                    definition,
                    edits,
                ));
            } else {
                self.check_unused_definition(definition);
            }
        }
    }

    fn check_unused_definition(&mut self, definition: Node<'a>) {
        let Some(identifier) = definition.identifier() else {
            return;
        };
        let kind = match definition.kind() {
            Kind::Class => "class",
            Kind::TypeAlias => "type alias",
            Kind::Parameter => match definition.parent() {
                Some(list) if list.is(Kind::ParameterList) => {
                    // What overrides or implements it may use it.
                    if list.enclosing(Kind::is_method).is_some_and(|method| {
                        method.parameter_list() == Some(list)
                            && (method.is_abstract() || method.is_external())
                    }) {
                        return;
                    }
                    "parameter"
                }
                _ => "variable",
            },
            Kind::TypeParameter => "variable",
            kind if kind.is_method() => "method",
            _ => "property",
        };
        let problem = self.unnecessary(definition, format!("Unused {kind}"));
        problem.at(identifier.range());
        if definition.is(Kind::Parameter) {
            let blank = Edit::replace(definition.range(), "_");
            problem.fix(Fix::edit("Ignore variable", definition, vec![blank]));
        }
    }
}

/// What the names in a module stand for, where an import is itself.
pub fn used_definitions<'a>(analysis: &Analysis<'a>, module: Node<'a>) -> FxHashSet<Node<'a>> {
    let mut used = FxHashSet::default();
    for node in module.subtree() {
        match node.kind() {
            Kind::UnqualifiedAccess => {
                used.extend(
                    analysis
                        .access(node)
                        .and_then(|(element, _)| element.node()),
                );
            }
            Kind::DeclaredType => used.extend(match node.type_qualifier() {
                Some(qualifier) => {
                    let name = unescape_identifier(qualifier.text());
                    analysis
                        .import_named(module, name)
                        .map(|import| import.node)
                }
                None => node
                    .name()
                    .and_then(|name| analysis.type_or_import(node, name)),
            }),
            Kind::DocComment => {
                let Some(documented) = node.parent() else {
                    continue;
                };
                for link in DocComment::of(node).links() {
                    let first = link.parts().next();
                    used.extend(first.and_then(|(name, _)| analysis.doc_name(name, documented)));
                }
            }
            _ => {}
        }
    }
    used
}

/// Deletes imports, with the line breaks after them.
pub fn remove_imports(imports: &[Node<'_>]) -> Vec<Edit> {
    let delete = |import: &Node<'_>| {
        let rest = &import.tree().text()[import.end()..];
        let blank = rest.len() - rest.trim_start_matches([' ', '\t', '\r']).len();
        let end = if rest[blank..].starts_with('\n') {
            import.end() + blank + 1
        } else {
            import.end()
        };
        Edit::delete(import.start()..end)
    };
    imports.iter().map(delete).collect()
}
