//! Functions written out where one is asked for.

use lsp_types::{CompletionItem, CompletionItemKind};

use super::items::{Items, Rank, places};
use crate::{
    analysis::{Type, TypeKind},
    format::is_identifier,
    syntax::Node,
};

impl<'a> Items<'_, 'a> {
    /// Adds a function for each type of one that an expression can have.
    pub fn add_lambdas(&mut self, expr: Node<'a>, expected: &Type<'a>) {
        let analysis = &self.request.analysis;
        // The names of the type parameters, as in `(Key) -> Value`, say what is what.
        let declared = analysis.unaliased(&analysis.declared_expected_type(expr));
        let expected = analysis.unaliased(expected);
        for (declared, expected) in declared.alternatives().iter().zip(expected.alternatives()) {
            let Some(function) = analysis.to_class(declared) else {
                continue;
            };
            let is_function = matches!(function.kind, TypeKind::Class(class, _)
                if analysis.is_function(class) && class != analysis.base.function);
            let Some((_, parameters)) = function.arguments().split_last().filter(|_| is_function)
            else {
                continue;
            };
            let names = self.parameter_names(parameters);
            let item = CompletionItem {
                label: format!("({}) -> …", names.join(", ")),
                kind: Some(CompletionItemKind::FUNCTION),
                detail: Some(expected.to_string()),
                ..CompletionItem::default()
            };
            let last = names.len() + 1;
            let code = format!("({}) -> ${{{last}:body}}", places(&names, 1));
            self.push(Rank::Expected, self.with_code(item, &code));
        }
    }

    /// A name for each parameter after its type, numbered if there are more of one.
    fn parameter_names(&self, types: &[Type<'a>]) -> Vec<String> {
        let int = self.request.analysis.base.int;
        let mut indices = 'i'..='z';
        let names: Vec<_> = types
            .iter()
            .map(|ty| match &ty.kind {
                TypeKind::Class(class, _) if *class == int => {
                    indices.next().unwrap_or('i').to_string()
                }
                TypeKind::Class(definition, _)
                | TypeKind::Alias(definition, _)
                | TypeKind::Variable(definition) => {
                    let name = definition.name().unwrap_or("param");
                    let mut chars = name.chars();
                    let first = chars.next().map(|char| char.to_ascii_lowercase());
                    let name: String = first.into_iter().chain(chars).collect();
                    // The type may be called after a keyword, as `Class` is.
                    if is_identifier(&name) {
                        name
                    } else {
                        "param".into()
                    }
                }
                _ => "param".to_owned(),
            })
            .collect();
        let is_shared = |name: &String| names.iter().filter(|other| *other == name).count() > 1;
        let numbered = names.iter().enumerate().map(|(index, name)| {
            if !is_shared(name) {
                return name.clone();
            }
            let earlier = names[..index].iter().filter(|other| *other == name);
            format!("{name}{}", earlier.count() + 1)
        });
        numbered.collect()
    }
}
