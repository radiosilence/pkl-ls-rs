//! What a name means, for the pop-up beside it.

use lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind, Position};

use super::{Request, Subject, Target};
use crate::{
    analysis::{Deprecation, Element, Substitution, Type},
    syntax::{Kind, Node},
    workspace::File,
};

/// How many of the modules that a pattern matches are listed.
const MAX_LISTED: usize = 20;

impl<'a> Request<'a> {
    pub fn hover(&self, position: Position) -> Option<Hover> {
        let subject = self.subject(self.offset(position))?;
        let value = match &subject.target {
            Target::Element(Element::Node(node)) => self.describe_use(*node, &subject),
            Target::Element(Element::Referenced(referenced)) => {
                let code = format!("{}: {}", referenced.name, referenced.ty);
                self.describe(&code, referenced.properties.first().copied())
            }
            Target::Value(ty) => {
                let class = self.analysis.definitions(&self.analysis.non_null(ty));
                self.describe(&ty.to_string(), class.first().copied())
            }
            Target::Modules(files) => match &files[..] {
                [] => return None,
                [file] => self.describe_definition(file.module()),
                files => self.list(files),
            },
        };
        Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            }),
            range: Some(self.range(self.file, subject.range)),
        })
    }

    /// Describes a definition as it is where its name is mentioned.
    fn describe_use(&self, definition: Node<'a>, subject: &Subject<'a>) -> String {
        if definition.is(Kind::Import)
            && let Some(module) = self.analysis.import_target(definition)
        {
            return self.describe_definition(module);
        }
        let ty = self.type_there(definition, subject);
        self.describe(&self.signature(definition, ty), Some(definition))
    }

    /// The type of what is defined elsewhere where it is mentioned.
    pub(super) fn type_there(
        &self,
        definition: Node<'a>,
        subject: &Subject<'a>,
    ) -> Option<Type<'a>> {
        let mention = subject.token.parent()?;
        match mention.kind() {
            _ if definition.kind().is_type_def() => None,
            kind if kind.is_access() => Some(self.analysis.expr_type(mention)),
            // What replaces a value without a type has one of its own.
            kind if kind.is_property() && definition.declared_type().is_none() => Some(
                self.analysis
                    .definition_type(mention, &Substitution::default()),
            ),
            _ => None,
        }
    }

    pub(super) fn describe_definition(&self, definition: Node<'a>) -> String {
        self.describe(&self.signature(definition, None::<Type>), Some(definition))
    }

    /// Code, with the documentation of what it is and the module that is in.
    fn describe(&self, code: &str, definition: Option<Node<'a>>) -> String {
        let mut sections = vec![format!("```pkl\n{code}\n```")];
        if let Some(definition) = definition {
            let deprecation = self.analysis.deprecation(definition);
            sections.extend(deprecation.as_ref().map(describe_deprecation));
            sections.extend(self.documentation(definition));
            let module = definition.module();
            let name = self.analysis.file(module).module_name();
            sections.push(format!("in [{name}]({})", self.link(module)));
        }
        sections.join("\n\n---\n\n")
    }

    fn list(&self, files: &[&'a File]) -> String {
        let mut lines: Vec<_> = files
            .iter()
            .take(MAX_LISTED)
            .map(|file| format!("- [{}]({})", file.module_name(), self.link(file.module())))
            .collect();
        if files.len() > MAX_LISTED {
            lines.push(format!("- and {} more", files.len() - MAX_LISTED));
        }
        lines.join("\n")
    }
}

pub(super) fn describe_deprecation(deprecation: &Deprecation) -> String {
    let mut text = String::from("**Deprecated**");
    if let Some(message) = &deprecation.message {
        text += &format!(": {message}");
    }
    if let Some(replacement) = &deprecation.replace_with {
        text += &format!("\n\nUse `{replacement}` instead.");
    }
    text
}
