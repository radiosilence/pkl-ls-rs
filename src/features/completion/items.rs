//! Items of a completion list.

use std::ops::Range;

use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionItemTag, CompletionTextEdit, Documentation,
    InsertTextFormat, InsertTextMode, MarkupContent, MarkupKind, TextEdit,
};
use rustc_hash::FxHashSet;

use crate::{
    analysis::{Bindings, Element, Substitution},
    features::{Client, Request, origin::Origin},
    render,
    syntax::{Kind, Node},
    workspace::Workspace,
};

/// What is offered first.
#[derive(Clone, Copy)]
pub(super) enum Rank {
    /// A value of the type that is asked for.
    Expected,
    Near,
    /// Something of `pkl:base`.
    Base,
    Keyword,
}

/// A list under construction.
pub(super) struct Items<'r, 'a> {
    pub request: &'r Request<'a>,
    /// The access that is being completed, if it is known to be one.
    pub access: Option<Node<'a>>,
    /// What was put into the module to read it, which its file does not have.
    insertion: Range<usize>,
    list: Vec<CompletionItem>,
    /// What there is, as what is nearer hides what is further away.
    labels: FxHashSet<String>,
}

impl<'r, 'a> Items<'r, 'a> {
    pub fn new(request: &'r Request<'a>, insertion: Range<usize>) -> Self {
        Self {
            request,
            access: None,
            insertion,
            list: Vec::new(),
            labels: FxHashSet::default(),
        }
    }

    pub fn into_vec(self) -> Vec<CompletionItem> {
        self.list
    }

    /// Adds an item unless there is one with its label.
    pub fn push(&mut self, rank: Rank, mut item: CompletionItem) {
        if self.labels.insert(item.label.clone()) {
            item.sort_text = Some(format!("{}{}", rank as u8, item.label));
            self.list.push(item);
        }
    }

    /// Makes an item insert code with places to fill in, such as `$1` and `${2:name}`.
    pub fn with_code(&self, item: CompletionItem, code: &str) -> CompletionItem {
        if self.request.client.snippets && code.contains('$') {
            return CompletionItem {
                insert_text: Some(code.to_owned()),
                insert_text_format: Some(InsertTextFormat::SNIPPET),
                insert_text_mode: code
                    .contains('\n')
                    .then_some(InsertTextMode::ADJUST_INDENTATION),
                ..item
            };
        }
        CompletionItem {
            insert_text: Some(without_places(code)),
            ..item
        }
    }

    /// Makes an item replace a part of the file.
    pub fn replacing(
        &self,
        item: CompletionItem,
        range: Range<usize>,
        text: String,
    ) -> CompletionItem {
        let range = self.request.range(self.request.file, range);
        CompletionItem {
            text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(range, text))),
            ..item
        }
    }

    pub fn add_element(
        &mut self,
        rank: Rank,
        name: &str,
        element: &Element<'a>,
        bindings: &Bindings<'a>,
    ) {
        let definition = match element {
            Element::Node(definition) => *definition,
            Element::Referenced(referenced) => {
                let mut item = self.name(name, CompletionItemKind::PROPERTY);
                item.detail = Some(referenced.ty.to_string());
                item.data = referenced
                    .properties
                    .first()
                    .and_then(|it| self.origin(*it));
                return self.push(rank, item);
            }
        };
        if definition.kind().is_method() {
            return self.add_method(rank, name, definition, bindings);
        }
        let mut item = self.name(name, kind_of(definition));
        item.detail = Some(
            if definition.kind().is_type_def() || definition.is(Kind::Import) {
                self.request.signature(definition, None)
            } else {
                self.type_of(definition, bindings)
            },
        );
        self.push(rank, self.with_origin(item, definition));
    }

    /// Adds a method, and once more with its type parameters if it has any.
    fn add_method(&mut self, rank: Rank, name: &str, method: Node<'a>, bindings: &Bindings<'a>) {
        let types: Vec<_> = method
            .parameters()
            .map(|parameter| render::ty(parameter.declared_type()))
            .collect();
        let types = types.join(", ");
        let parameters: Vec<_> = method
            .parameters()
            .map(|parameter| parameter.name().unwrap_or("_"))
            .collect();
        let generics: Vec<_> = method.type_parameters().filter_map(Node::name).collect();
        let detail = self.type_of(method, bindings);
        let mut add = |generics: &[&str]| {
            let (shown, chosen) = if generics.is_empty() {
                (String::new(), String::new())
            } else {
                let chosen = places(generics, 1);
                (format!("<{}>", generics.join(", ")), format!("<{chosen}>"))
            };
            let name_as_code = render::identifier(name);
            let parameters = places(&parameters, generics.len() + 1);
            let item = CompletionItem {
                label: format!("{name_as_code}{shown}({types})"),
                filter_text: Some(name.to_owned()),
                kind: Some(CompletionItemKind::METHOD),
                detail: Some(detail.clone()),
                ..CompletionItem::default()
            };
            let item = self.with_code(
                item,
                &format!("{}{chosen}({parameters})", escape(&name_as_code)),
            );
            self.push(rank, self.with_origin(item, method));
        };
        add(&[]);
        if !generics.is_empty() {
            add(&generics);
        }
    }

    /// An item for a name, which is inserted with backticks if it needs them.
    pub fn name(&self, name: &str, kind: CompletionItemKind) -> CompletionItem {
        let code = render::identifier(name);
        CompletionItem {
            label: name.to_owned(),
            kind: Some(kind),
            insert_text: (code != name).then(|| code.into_owned()),
            ..CompletionItem::default()
        }
    }

    pub fn type_of(&self, definition: Node<'a>, bindings: &Bindings<'a>) -> String {
        let substitution = Substitution::of(bindings.clone());
        self.request
            .analysis
            .type_in_use(self.access, definition, &substitution)
            .to_string()
    }

    pub fn with_origin(&self, item: CompletionItem, definition: Node<'a>) -> CompletionItem {
        let is_deprecated = self.request.analysis.deprecation(definition).is_some();
        CompletionItem {
            data: self.origin(definition),
            tags: is_deprecated.then(|| vec![CompletionItemTag::DEPRECATED]),
            ..item
        }
    }

    /// Where something in the module as it was read is in its file.
    pub fn in_file(&self, offset: usize) -> usize {
        if offset > self.insertion.start {
            offset - self.insertion.len()
        } else {
            offset
        }
    }

    fn origin(&self, definition: Node<'a>) -> Option<serde_json::Value> {
        let file = self.request.analysis.file(definition);
        let origin = Origin::of(file, definition);
        let is_as_in_file = std::ptr::eq(definition.tree(), file.module().tree());
        if is_as_in_file {
            return origin.to_value();
        }
        origin
            .starting_at(self.in_file(definition.start()))
            .to_value()
    }
}

/// Adds the documentation to an item that an editor shows more of.
pub fn resolve_completion(
    workspace: &Workspace,
    client: &Client,
    item: CompletionItem,
) -> CompletionItem {
    let describe = || {
        let definition = Origin::from_value(item.data.as_ref()?)?.find(workspace)?;
        let file = workspace.file(definition.tree().file());
        Some(Request::new(workspace, file, client).describe_definition(definition))
    };
    let documentation = describe().map(|value| {
        Documentation::MarkupContent(MarkupContent {
            kind: MarkupKind::Markdown,
            value,
        })
    });
    CompletionItem {
        documentation: documentation.or(item.documentation),
        ..item
    }
}

fn kind_of(definition: Node<'_>) -> CompletionItemKind {
    match definition.kind() {
        Kind::Import | Kind::Module => CompletionItemKind::MODULE,
        Kind::Class | Kind::TypeAlias => CompletionItemKind::CLASS,
        Kind::TypeParameter => CompletionItemKind::TYPE_PARAMETER,
        Kind::Parameter => CompletionItemKind::VARIABLE,
        _ => CompletionItemKind::PROPERTY,
    }
}

/// `${1:a}, ${2:b}`
pub(super) fn places(names: &[impl AsRef<str>], first: usize) -> String {
    let places = names.iter().zip(first..);
    let places = places.map(|(name, number)| format!("${{{number}:{}}}", escape(name.as_ref())));
    places.collect::<Vec<_>>().join(", ")
}

/// Makes code part of what has places to fill in.
pub(super) fn escape(code: &str) -> String {
    let mut escaped = String::with_capacity(code.len());
    for char in code.chars() {
        if matches!(char, '$' | '}' | '\\') {
            escaped.push('\\');
        }
        escaped.push(char);
    }
    escaped
}

/// The code for an editor that has no use for places, which are left with what they suggest.
fn without_places(code: &str) -> String {
    let mut plain = String::with_capacity(code.len());
    let mut chars = code.chars().peekable();
    let mut in_place = false;
    while let Some(char) = chars.next() {
        match char {
            '\\' => plain.extend(chars.next()),
            '$' => {
                in_place = chars.next_if_eq(&'{').is_some();
                while chars.next_if(char::is_ascii_digit).is_some() {}
                if in_place {
                    chars.next_if_eq(&':');
                }
            }
            '}' if in_place => in_place = false,
            char => plain.push(char),
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_can_go_without_its_places() {
        for (code, plain) in [
            ("foo(${1:a}, ${2:b})", "foo(a, b)"),
            ("foo {\n  $1\n}", "foo {\n  \n}"),
            ("[\"$1\"] = $2", "[\"\"] = "),
            ("\\${1\\}", "${1}"),
        ] {
            assert_eq!(without_places(code), plain);
        }
        assert_eq!(without_places(&escape("a$b{c}\\d")), "a$b{c}\\d");
    }
}
