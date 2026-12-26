//! Every place that names something.

use std::ops::Range;

use lsp_types::{DocumentHighlight, DocumentHighlightKind, Location, Position};
use memchr::memmem;

use super::{Request, Subject, Target, subject::documented};
use crate::{
    analysis::Element,
    syntax::{DocComment, Kind, Node, unescape_identifier},
    workspace::File,
};

/// One place that names what is searched for.
#[derive(Clone)]
pub struct Mention<'a> {
    pub file: &'a File,
    pub range: Range<usize>,
    pub role: Role,
    /// The token that names it, or the comment or string that does.
    pub token: Node<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// It is defined there, or defined again.
    Definition,
    /// It is given a value there.
    Assignment,
    Use,
}

/// What to search for.
pub(super) struct Search<'r, 'a> {
    request: &'r Request<'a>,
    /// The first definition of it.
    pub definition: Node<'a>,
    pub name: String,
}

impl<'a> Request<'a> {
    /// Every mention of what a caret is on in `files`, which has to have the module asked about.
    pub fn references(
        &self,
        position: Position,
        files: &[&'a File],
        includes_definition: bool,
    ) -> Vec<Location> {
        let Some(search) = self.search(self.offset(position)) else {
            return Vec::new();
        };
        search
            .in_files(files)
            .into_iter()
            .filter(|mention| includes_definition || mention.role != Role::Definition)
            .filter_map(|mention| {
                Some(Location {
                    uri: self.client.url(mention.file)?,
                    range: self.range(mention.file, mention.range),
                })
            })
            .collect()
    }

    /// Every mention in this module of what a caret is on.
    pub fn highlights(&self, position: Position) -> Vec<DocumentHighlight> {
        let Some(search) = self.search(self.offset(position)) else {
            return Vec::new();
        };
        search
            .in_file(self.file)
            .into_iter()
            .map(|mention| DocumentHighlight {
                range: self.range(self.file, mention.range),
                kind: Some(match mention.role {
                    Role::Use => DocumentHighlightKind::READ,
                    Role::Definition | Role::Assignment => DocumentHighlightKind::WRITE,
                }),
            })
            .collect()
    }

    pub(super) fn search(&self, offset: usize) -> Option<Search<'_, 'a>> {
        let Subject { target, .. } = self.subject(offset)?;
        let definition = match target {
            Target::Element(Element::Node(node)) => node,
            Target::Element(Element::Referenced(referenced)) => *referenced.properties.first()?,
            Target::Modules(files) => match &files[..] {
                [file] => file.module(),
                _ => return None,
            },
            Target::Value(_) => return None,
        };
        self.search_for(definition)
    }

    pub(super) fn search_for(&self, definition: Node<'a>) -> Option<Search<'_, 'a>> {
        let definition = self.analysis.first_definition(definition);
        let name = match definition.kind() {
            Kind::Module => self.analysis.file(definition).short_name().to_owned(),
            Kind::Import => {
                let module = definition.module();
                let imports = self.analysis.imports(module);
                let import = imports.iter().find(|import| import.node == definition)?;
                import.name.clone().into_owned()
            }
            _ => definition.name()?.to_owned(),
        };
        Some(Search {
            request: self,
            definition,
            name,
        })
    }
}

impl<'a> Search<'_, 'a> {
    /// Whether only the module that defines it can name it.
    pub fn is_local(&self) -> bool {
        match self.definition.kind() {
            Kind::Module | Kind::Class | Kind::TypeAlias => self.definition.is_local(),
            Kind::ClassProperty | Kind::ClassMethod => self.definition.is_local(),
            // What an object has can be read from anywhere, but nothing says what it is there.
            _ => true,
        }
    }

    pub fn in_files(&self, files: &[&'a File]) -> Vec<Mention<'a>> {
        if self.is_local() {
            return self.in_file(self.request.analysis.file(self.definition));
        }
        let mut mentions = Vec::new();
        for (request, files) in self.request.by_project(files) {
            // The same name can stand for something else in a project with other dependencies.
            let search = Search {
                request: &request,
                definition: self.definition,
                name: self.name.clone(),
            };
            mentions.extend(files.iter().flat_map(|file| search.in_file(file)));
        }
        mentions
    }

    pub fn in_file(&self, file: &'a File) -> Vec<Mention<'a>> {
        if self.definition.is(Kind::Module) {
            return self.of_module(file);
        }
        let mut mentions = Vec::new();
        if memmem::find(file.text().as_bytes(), self.name.as_bytes()).is_none() {
            return mentions;
        }
        for token in file.module().subtree() {
            match token.kind() {
                Kind::Identifier if unescape_identifier(token.text()) == self.name => {
                    mentions.extend(self.by_identifier(file, token));
                }
                Kind::DocComment => self.each_in_doc(file, token, &mut mentions),
                // An import that does not say what it is called is called after its URI.
                Kind::Import if token == self.definition && token.identifier().is_none() => {
                    mentions.extend(token.module_uri().map(|uri| Mention {
                        file,
                        range: uri.string_contents(),
                        role: Role::Definition,
                        token: uri,
                    }));
                }
                _ => {}
            }
        }
        mentions
    }

    fn by_identifier(&self, file: &'a File, token: Node<'a>) -> Option<Mention<'a>> {
        let analysis = &self.request.analysis;
        let is_wanted = |node: &Node<'a>| analysis.first_definition(*node) == self.definition;
        let is_named = match analysis.named(token)? {
            Element::Node(node) => is_wanted(&node),
            Element::Referenced(referenced) => referenced.properties.iter().any(is_wanted),
        };
        is_named.then(|| Mention {
            file,
            range: token.range(),
            role: self.role_of(token),
            token,
        })
    }

    fn role_of(&self, token: Node<'a>) -> Role {
        let Some(parent) = token.parent() else {
            return Role::Use;
        };
        match parent.kind() {
            kind if kind.is_property() => {
                if self.request.analysis.is_definition(parent) || parent == self.definition {
                    Role::Definition
                } else {
                    Role::Assignment
                }
            }
            Kind::MethodHeader
            | Kind::Class
            | Kind::TypeAlias
            | Kind::Parameter
            | Kind::TypeParameter
            | Kind::Import => Role::Definition,
            _ => Role::Use,
        }
    }

    fn each_in_doc(&self, file: &'a File, comment: Node<'a>, mentions: &mut Vec<Mention<'a>>) {
        if !comment.text().contains(&self.name) {
            return;
        }
        let Some(documented) = documented(comment) else {
            return;
        };
        let analysis = &self.request.analysis;
        let doc = DocComment::of(comment);
        for (path, range) in doc.links().flat_map(|link| link.parts()) {
            let name = path.rsplit('.').next().unwrap_or(path);
            let name = unescape_identifier(name.strip_suffix("()").unwrap_or(name));
            if name != self.name {
                continue;
            }
            let target = if path.contains('.') {
                analysis.doc_target(path, documented)
            } else {
                analysis.doc_name(path, documented)
            };
            if target.is_some_and(|it| analysis.first_definition(it) == self.definition) {
                let suffix = if path.ends_with("()") { 2 } else { 0 };
                mentions.push(Mention {
                    file,
                    range: range.start..range.end - suffix,
                    role: Role::Use,
                    token: comment,
                });
            }
        }
    }

    /// Where a file says its module's name, or leads to it.
    fn of_module(&self, file: &'a File) -> Vec<Mention<'a>> {
        let analysis = &self.request.analysis;
        let mut mentions = Vec::new();
        file.module().walk(|node| {
            let kind = node.kind();
            if node.is(Kind::ModuleClause) && node.module() == self.definition {
                let name = node.child_of(Kind::QualifiedIdentifier);
                mentions.extend(name.map(|name| Mention {
                    file,
                    range: name.range(),
                    role: Role::Definition,
                    token: name,
                }));
            }
            if kind.has_module_uri() && analysis.import_target(node) == Some(self.definition) {
                mentions.extend(node.module_uri().map(|uri| Mention {
                    file,
                    range: uri.string_contents(),
                    role: Role::Use,
                    token: uri,
                }));
            }
            !kind.is_type()
        });
        mentions
    }
}
