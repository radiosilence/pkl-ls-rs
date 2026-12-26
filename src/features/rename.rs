//! Giving something another name everywhere.

use std::ops::ControlFlow;

use lsp_types::{Position, PrepareRenameResponse, WorkspaceEdit};
use thiserror::Error;

use super::{Mention, Request, references::Search};
use crate::{
    analysis::{Lookup, Step},
    edit::Edit,
    render,
    syntax::{Kind, Node, unescape_identifier},
    workspace::File,
};

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum RenameError {
    #[error("There is nothing here that can be renamed.")]
    Nothing,
    #[error("`{0}` cannot be a name.")]
    Invalid(String),
    #[error("No type declares `{0}`, so what reads it cannot all be found.")]
    Undeclared(String),
    #[error("`{name}` is defined in `{module}`, which cannot be changed.")]
    ReadOnly { name: String, module: String },
    #[error("`{name}` already means something else in `{module}`, line {line}.")]
    Taken {
        name: String,
        module: String,
        line: usize,
    },
}

impl<'a> Request<'a> {
    /// What would be renamed at a caret, and the name to start from.
    pub fn prepare_rename(&self, position: Position) -> Result<PrepareRenameResponse, RenameError> {
        let offset = self.offset(position);
        let search = self.renamable(offset)?;
        let subject = self.subject(offset).ok_or(RenameError::Nothing)?;
        Ok(PrepareRenameResponse::RangeWithPlaceholder {
            range: self.range(self.file, subject.range),
            placeholder: search.name,
        })
    }

    /// Renames what a caret is on in `files`, which are the modules that may change.
    pub fn rename(
        &self,
        position: Position,
        name: &str,
        files: &[&'a File],
    ) -> Result<WorkspaceEdit, RenameError> {
        let search = self.renamable(self.offset(position))?;
        let name = unescape_identifier(name.trim());
        if name.is_empty() || name.contains(['`', '\n', '\r']) {
            return Err(RenameError::Invalid(name.to_owned()));
        }
        let renaming = Renaming {
            request: self,
            search,
            name,
        };
        let mentions = renaming.search.in_files(files);
        renaming.check(&mentions, files)?;
        let edits = mentions.iter().map(|it| (it.file, renaming.edit(it)));
        Ok(self.workspace_edit(edits))
    }

    fn renamable(&self, offset: usize) -> Result<Search<'_, 'a>, RenameError> {
        let search = self.search(offset).ok_or(RenameError::Nothing)?;
        if search.definition.is(Kind::Module) {
            return Err(RenameError::Nothing);
        }
        let file = self.analysis.file(search.definition);
        if !file.is_editable() {
            return Err(RenameError::ReadOnly {
                name: search.name,
                module: file.module_name().to_owned(),
            });
        }
        // Such as what a `Dynamic` has, which can be read from anywhere.
        if search.definition.is(Kind::ObjectProperty) && !search.definition.is_local() {
            return Err(RenameError::Undeclared(search.name));
        }
        Ok(search)
    }
}

struct Renaming<'r, 'a> {
    request: &'r Request<'a>,
    search: Search<'r, 'a>,
    name: &'r str,
}

/// What a lookup of either name gets to first.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Nearest {
    Renamed,
    /// Something that has the new name already.
    Other,
}

impl<'a> Renaming<'_, 'a> {
    fn edit(&self, mention: &Mention<'a>) -> Edit {
        let name = render::identifier(self.name);
        if mention.token.is(Kind::StringConstant) {
            // The import does not say what it is called yet.
            return Edit::insert(mention.token.end(), format!(" as {name}"));
        }
        Edit::replace(mention.range.clone(), name)
    }

    /// Makes sure that every name still stands for what it does now.
    fn check(&self, mentions: &[Mention<'a>], files: &[&'a File]) -> Result<(), RenameError> {
        if self.name == self.search.name {
            return Ok(());
        }
        let own_file = [self.request.analysis.file(self.search.definition)];
        let files = if self.search.is_local() {
            &own_file
        } else {
            files
        };
        let captured = mentions
            .iter()
            // An import that does not say what it is called is named by its string.
            .filter(|mention| {
                matches!(
                    mention.token.kind(),
                    Kind::Identifier | Kind::StringConstant
                )
            })
            .map(|mention| mention.token)
            .find(|token| {
                self.has_namesake(*token) || self.nearest(*token) == Some(Nearest::Other)
            });
        let captures = || {
            files.iter().find_map(|file| {
                let mut tokens = file.module().subtree();
                tokens.find(|token| {
                    token.is(Kind::Identifier)
                        && unescape_identifier(token.text()) == self.name
                        && self.nearest(*token) == Some(Nearest::Renamed)
                })
            })
        };
        let Some(token) = captured
            .or_else(|| self.namesake_below(files))
            .or_else(captures)
        else {
            return Ok(());
        };
        let file = self.request.analysis.file(token);
        Err(RenameError::Taken {
            name: self.name.to_owned(),
            module: file.module_name().to_owned(),
            line: file.lines.line_of(token.start()) + 1,
        })
    }

    /// Something of the new name in what extends the class or module that this is a member of.
    fn namesake_below(&self, files: &[&'a File]) -> Option<Node<'a>> {
        let definition = self.search.definition;
        let kind = definition.kind();
        let owner = definition
            .owner()
            .filter(|_| kind.is_module_member() && !definition.is_local())?;
        self.request
            .subclasses(owner, files, false)
            .into_iter()
            .flat_map(Node::members)
            .find(|member| {
                !member.is_local()
                    && member.kind().is_method() == kind.is_method()
                    && member.name() == Some(self.name)
            })?
            .identifier()
    }

    /// Whether what is defined here would have a sibling, or inherit something, of the new name.
    fn has_namesake(&self, token: Node<'a>) -> bool {
        let analysis = &self.request.analysis;
        let mut definition = token.parent();
        if definition.is_some_and(|it| it.is(Kind::MethodHeader)) {
            definition = definition.and_then(Node::parent);
        }
        let Some(definition) = definition else {
            return false;
        };
        let kind = definition.kind();
        let is_method = kind.is_method();
        let is_definition = is_method
            || kind.is_property()
            || kind.is_type_def()
            || matches!(kind, Kind::Parameter | Kind::TypeParameter | Kind::Import);
        let Some(scope) = definition.parent().filter(|_| is_definition) else {
            return false;
        };
        let mut siblings = scope.children().filter(|it| *it != definition);
        let is_namesake = |sibling: Node<'a>| {
            sibling.kind().is_method() == is_method && sibling.name() == Some(self.name)
        };
        let imports = scope.is(Kind::Module) && !is_method;
        if siblings.any(is_namesake) || imports && analysis.import_named(scope, self.name).is_some()
        {
            return true;
        }
        let is_inherited = matches!(kind, Kind::ClassProperty | Kind::ClassMethod);
        definition
            .owner()
            .filter(|_| is_inherited)
            .is_some_and(|owner| {
                let members = analysis.members(owner);
                let named = if is_method {
                    &members.methods
                } else {
                    &members.types_and_properties
                };
                named.contains_key(self.name)
            })
    }

    /// What a lookup from where a name is used would get to first, if either.
    fn nearest(&self, token: Node<'a>) -> Option<Nearest> {
        let analysis = &self.request.analysis;
        let mut nearest = None;
        let mut visit = |name: &str, node: Option<Node<'a>>| {
            if name == self.name {
                nearest = Some(Nearest::Other);
            } else if name == self.search.name
                && node.is_some_and(|it| analysis.first_definition(it) == self.search.definition)
            {
                nearest = Some(Nearest::Renamed);
            } else {
                return ControlFlow::Continue(());
            }
            ControlFlow::Break(())
        };
        let parent = token.parent()?;
        if parent.is(Kind::UnqualifiedAccess) {
            let lookup = Lookup {
                is_property: parent.is_property_access(),
                includes_types: true,
                ..Lookup::default()
            };
            let _ = analysis.each_in_scope(parent, None, &lookup, &mut |step| match step {
                Step::Element { name, element, .. } => visit(name, element.node()),
                _ => ControlFlow::Continue(()),
            });
        } else if parent.is(Kind::QualifiedIdentifier) {
            let ty = parent.parent().filter(|it| it.is(Kind::DeclaredType))?;
            // Only the first name is looked up from here.
            if ty.type_qualifier().is_some_and(|first| first != token) {
                return None;
            }
            let _ = analysis.each_type(ty, None, &mut |name, node| visit(name, Some(node)));
        }
        nearest
    }
}
