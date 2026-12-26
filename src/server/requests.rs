//! What the editor asks for, and which feature answers it.

use lsp_server::ErrorCode;
use lsp_types::{
    CodeActionOrCommand, DocumentSymbolResponse, FileRename, GotoDefinitionResponse, Location,
    LocationLink, SemanticTokens, SemanticTokensRangeResult, SemanticTokensResult,
    TextDocumentIdentifier, TextDocumentPositionParams, Url, WorkspaceSymbolResponse, request::*,
};
use serde_json::{Value, to_value};

use super::Server;
use crate::{
    features::{self, Move, RenameError, follow_moves, resolve_completion, workspace_symbols},
    workspace::File,
};

/// An answer, or `None` if it is given later.
pub(super) type Answer = Result<Option<Value>, (ErrorCode, String)>;

pub(super) fn invalid(message: String) -> (ErrorCode, String) {
    (ErrorCode::InvalidParams, message)
}

impl From<RenameError> for Refusal {
    fn from(error: RenameError) -> Self {
        Self(error.to_string())
    }
}

/// Why something that was asked for in the right way cannot be had.
struct Refusal(String);

/// Answers one kind of request.
fn on<R: Request>(params: &Value, answer: impl FnOnce(R::Params) -> R::Result) -> Answer {
    try_on::<R>(params, |params| Ok(answer(params)))
}

fn try_on<R: Request>(
    params: &Value,
    answer: impl FnOnce(R::Params) -> Result<R::Result, Refusal>,
) -> Answer {
    let params = serde::Deserialize::deserialize(params)
        .map_err(|error| invalid(format!("{} cannot be read: {error}", R::METHOD)))?;
    let answer = answer(params).map_err(|Refusal(reason)| (ErrorCode::RequestFailed, reason))?;
    let answer = to_value(answer).map_err(|error| (ErrorCode::InternalError, error.to_string()))?;
    Ok(Some(answer))
}

impl Server {
    pub(super) fn try_answer(&mut self, request: &lsp_server::Request) -> Answer {
        let params = &request.params;
        match request.method.as_str() {
            HoverRequest::METHOD => on::<HoverRequest>(params, |it| {
                self.at(&it.text_document_position_params, features::Request::hover)
            }),
            Completion::METHOD => on::<Completion>(params, |it| {
                let items = self.at(&it.text_document_position, |request, position| {
                    Some(request.completion(position))
                });
                items.map(Into::into)
            }),
            ResolveCompletionItem::METHOD => on::<ResolveCompletionItem>(params, |item| {
                resolve_completion(&self.workspace, &self.client, item)
            }),
            SignatureHelpRequest::METHOD => on::<SignatureHelpRequest>(params, |it| {
                self.at(
                    &it.text_document_position_params,
                    features::Request::signature_help,
                )
            }),
            GotoDefinition::METHOD => on::<GotoDefinition>(params, |it| {
                let links = self.at(
                    &it.text_document_position_params,
                    features::Request::definition,
                );
                Some(goto(links, self.abilities.links_definitions))
            }),
            GotoDeclaration::METHOD => on::<GotoDeclaration>(params, |it| {
                let links = self.at(
                    &it.text_document_position_params,
                    features::Request::declaration,
                );
                Some(goto(links, self.abilities.links_declarations))
            }),
            GotoTypeDefinition::METHOD => on::<GotoTypeDefinition>(params, |it| {
                let links = self.at(
                    &it.text_document_position_params,
                    features::Request::type_definition,
                );
                Some(goto(links, self.abilities.links_type_definitions))
            }),
            DocumentHighlightRequest::METHOD => on::<DocumentHighlightRequest>(params, |it| {
                let at = &it.text_document_position_params;
                Some(self.at(at, features::Request::highlights))
            }),
            DocumentSymbolRequest::METHOD => on::<DocumentSymbolRequest>(params, |it| {
                let symbols = self.about(&it.text_document.uri, |it| Some(it.document_symbols()));
                symbols.map(DocumentSymbolResponse::Nested)
            }),
            DocumentLinkRequest::METHOD => on::<DocumentLinkRequest>(params, |it| {
                Some(self.about(&it.text_document.uri, |it| it.document_links()))
            }),
            FoldingRangeRequest::METHOD => on::<FoldingRangeRequest>(params, |it| {
                Some(self.about(&it.text_document.uri, |it| it.folding_ranges()))
            }),
            SelectionRangeRequest::METHOD => on::<SelectionRangeRequest>(params, |it| {
                self.about(&it.text_document.uri, |request| {
                    Some(request.selection_ranges(&it.positions))
                })
            }),
            InlayHintRequest::METHOD => on::<InlayHintRequest>(params, |it| {
                Some(self.about(&it.text_document.uri, |request| {
                    request.inlay_hints(it.range)
                }))
            }),
            SemanticTokensFullRequest::METHOD => on::<SemanticTokensFullRequest>(params, |it| {
                Some(SemanticTokensResult::Tokens(
                    self.tokens(&it.text_document.uri, None),
                ))
            }),
            SemanticTokensRangeRequest::METHOD => on::<SemanticTokensRangeRequest>(params, |it| {
                Some(SemanticTokensRangeResult::Tokens(
                    self.tokens(&it.text_document.uri, Some(it.range)),
                ))
            }),
            CodeActionRequest::METHOD => on::<CodeActionRequest>(params, |it| {
                let actions = self.about(&it.text_document.uri, |request| {
                    request.code_actions(it.range)
                });
                let actions = actions.into_iter().filter(|action| match &it.context.only {
                    Some(only) => only.iter().any(|kind| {
                        action.kind.as_ref().is_some_and(|own| {
                            own == kind || own.as_str().starts_with(&format!("{}.", kind.as_str()))
                        })
                    }),
                    None => true,
                });
                Some(actions.map(CodeActionOrCommand::CodeAction).collect())
            }),
            Formatting::METHOD => {
                on::<Formatting>(params, |it| self.format(&it.text_document.uri, None))
            }
            RangeFormatting::METHOD => on::<RangeFormatting>(params, |it| {
                self.format(&it.text_document.uri, Some(it.range))
            }),
            PrepareRenameRequest::METHOD => try_on::<PrepareRenameRequest>(params, |it| {
                let renamed = self.at(&it, |request, position| {
                    Some(request.prepare_rename(position))
                });
                Ok(renamed.transpose()?)
            }),
            ExecuteCommand::METHOD => {
                let params = serde::Deserialize::deserialize(params)
                    .map_err(|error| invalid(format!("The command cannot be read: {error}")))?;
                self.execute(params, &request.id)
            }
            "pkl/fileContents" => {
                let document: TextDocumentIdentifier =
                    serde::Deserialize::deserialize(params.get(0).unwrap_or(params))
                        .map_err(|error| invalid(format!("The URI cannot be read: {error}")))?;
                let file = self.workspace.module(&self.client.place(&document.uri));
                Ok(Some(file.map_or("", File::text).into()))
            }
            "pkl/downloadPackage" => self.download_package(params, &request.id),
            "pkl/syncProjects" => {
                self.sync_projects(Some(request.id.clone()));
                Ok(None)
            }
            _ => self.answer_everywhere(request),
        }
    }

    /// Answers what is about every module of the workspace.
    fn answer_everywhere(&mut self, request: &lsp_server::Request) -> Answer {
        let params = &request.params;
        match request.method.as_str() {
            References::METHOD => on::<References>(params, |it| {
                let server = self.everywhere();
                let files = server.files();
                server.at(&it.text_document_position, |request, position| {
                    let includes_definition = it.context.include_declaration;
                    Some(request.references(position, &files, includes_definition))
                })
            }),
            GotoImplementation::METHOD => on::<GotoImplementation>(params, |it| {
                let server = self.everywhere();
                let files = server.files();
                let at = &it.text_document_position_params;
                Some(GotoDefinitionResponse::Array(
                    server.at(at, |request, position| {
                        request.implementations(position, &files)
                    }),
                ))
            }),
            Rename::METHOD => try_on::<Rename>(params, |it| {
                let server = self.everywhere();
                let files = server.files();
                let renamed = server.at(&it.text_document_position, |request, position| {
                    Some(request.rename(position, &it.new_name, &files))
                });
                Ok(renamed.transpose()?)
            }),
            WorkspaceSymbolRequest::METHOD => on::<WorkspaceSymbolRequest>(params, |it| {
                let server = self.everywhere();
                let symbols = workspace_symbols(
                    &server.workspace,
                    &server.client,
                    &server.files(),
                    &it.query,
                );
                Some(WorkspaceSymbolResponse::Flat(symbols))
            }),
            CallHierarchyPrepare::METHOD => on::<CallHierarchyPrepare>(params, |it| {
                let at = &it.text_document_position_params;
                let item = self.at(at, features::Request::call_hierarchy);
                item.map(|item| vec![item])
            }),
            CallHierarchyIncomingCalls::METHOD => on::<CallHierarchyIncomingCalls>(params, |it| {
                let server = self.everywhere();
                let files = server.files();
                Some(server.about(&it.item.uri, |request| {
                    request.incoming_calls(&it.item, &files)
                }))
            }),
            CallHierarchyOutgoingCalls::METHOD => on::<CallHierarchyOutgoingCalls>(params, |it| {
                Some(self.about(&it.item.uri, |request| request.outgoing_calls(&it.item)))
            }),
            TypeHierarchyPrepare::METHOD => on::<TypeHierarchyPrepare>(params, |it| {
                let at = &it.text_document_position_params;
                let item = self.at(at, features::Request::type_hierarchy);
                item.map(|item| vec![item])
            }),
            TypeHierarchySupertypes::METHOD => on::<TypeHierarchySupertypes>(params, |it| {
                Some(self.about(&it.item.uri, |request| request.supertypes(&it.item)))
            }),
            TypeHierarchySubtypes::METHOD => on::<TypeHierarchySubtypes>(params, |it| {
                let server = self.everywhere();
                let files = server.files();
                Some(server.about(&it.item.uri, |request| request.subtypes(&it.item, &files)))
            }),
            WillRenameFiles::METHOD => on::<WillRenameFiles>(params, |it| {
                let server = self.everywhere();
                let moves: Vec<_> = it.files.iter().filter_map(moved).collect();
                follow_moves(&server.workspace, &server.client, &server.files(), &moves)
            }),
            method => Err((
                ErrorCode::MethodNotFound,
                format!("{method} is not supported."),
            )),
        }
    }

    /// The server once it has read every module there is.
    fn everywhere(&mut self) -> &Self {
        self.read_all();
        self
    }

    /// Asks about a module, which has the default answer if there is none.
    fn about<'a, T: Default>(
        &'a self,
        uri: &Url,
        ask: impl FnOnce(&features::Request<'a>) -> T,
    ) -> T {
        let Some(file) = self.workspace.module(&self.client.place(uri)) else {
            return T::default();
        };
        ask(&features::Request::new(&self.workspace, file, &self.client))
    }

    /// Asks about a position in a module.
    fn at<'a, T: Default>(
        &'a self,
        at: &TextDocumentPositionParams,
        ask: impl FnOnce(&features::Request<'a>, lsp_types::Position) -> T,
    ) -> T {
        self.about(&at.text_document.uri, |request| ask(request, at.position))
    }

    fn tokens(&self, uri: &Url, range: Option<lsp_types::Range>) -> SemanticTokens {
        SemanticTokens {
            result_id: None,
            data: self.about(uri, |request| request.semantic_tokens(range)),
        }
    }

    /// What formatting changes, which is nothing in a module that cannot be parsed. That it
    /// cannot is among its problems already.
    fn format(
        &self,
        uri: &Url,
        range: Option<lsp_types::Range>,
    ) -> Option<Vec<lsp_types::TextEdit>> {
        let version = self.workspace.settings().grammar_version;
        self.about(uri, |request| request.formatting(range, version).ok())
    }
}

/// Definitions as an editor takes them.
fn goto(links: Vec<LocationLink>, takes_links: bool) -> GotoDefinitionResponse {
    if takes_links {
        return GotoDefinitionResponse::Link(links);
    }
    let locations = links
        .into_iter()
        .map(|link| Location::new(link.target_uri, link.target_selection_range));
    GotoDefinitionResponse::Array(locations.collect())
}

fn moved(file: &FileRename) -> Option<Move> {
    let place = |uri: &str| {
        Url::parse(uri)
            .ok()
            .map(|uri| crate::workspace::Place::from_uri(uri.as_str()))
    };
    Some(Move {
        from: place(&file.old_uri)?,
        to: place(&file.new_uri)?,
    })
}
