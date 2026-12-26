//! What an editor says it can do, and what this server does in return.

use lsp_types::{
    CallHierarchyServerCapability, ClientCapabilities, CodeActionKind, CodeActionOptions,
    CompletionOptions, DeclarationCapability, DocumentLinkOptions, ExecuteCommandOptions,
    FileOperationFilter, FileOperationPattern, FileOperationPatternKind,
    FileOperationRegistrationOptions, FoldingRangeProviderCapability, HoverProviderCapability,
    ImplementationProviderCapability, InitializeParams, OneOf, PositionEncodingKind, RenameOptions,
    SelectionRangeProviderCapability, SemanticTokensFullOptions, SemanticTokensOptions,
    ServerCapabilities, SignatureHelpOptions, TextDocumentSyncCapability, TextDocumentSyncKind,
    TextDocumentSyncOptions, TextDocumentSyncSaveOptions, TypeDefinitionProviderCapability,
    WorkDoneProgressOptions, WorkspaceFileOperationsServerCapabilities,
    WorkspaceFoldersServerCapabilities, WorkspaceServerCapabilities,
};
use serde::Deserialize;
use serde_json::Value;

use crate::{
    features::{Client, Copies, DOWNLOAD_PACKAGE, legend},
    syntax::Encoding,
    workspace::cache_directory,
};

/// The command that syncs projects.
pub const SYNC_PROJECTS: &str = "pkl.syncProjects";

/// What the extensions that were written for pkl-lsp send with `initialize`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    render_open_file_command_in_docs: bool,
    extended_client_capabilities: Option<Extended>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Extended {
    actionable_runtime_notifications: bool,
    pkl_configure_command: bool,
}

/// What the server itself has to know about an editor. What features do is in [`Client`].
#[derive(Debug, Default)]
pub struct Abilities {
    pub links_definitions: bool,
    pub links_declarations: bool,
    pub links_type_definitions: bool,
    /// Whether it can be asked for settings, and to say when they change.
    pub has_configuration: bool,
    pub registers_configuration: bool,
    pub watches_files: bool,
    pub shows_progress: bool,
    pub refreshes_tokens: bool,
    pub refreshes_hints: bool,
    /// Whether a message can come with a button that opens a setting.
    pub opens_settings: bool,
    /// Whether an extension runs the commands itself. It could not start if they were also ours.
    has_commands: bool,
}

/// Reads what an editor can do.
pub fn read(params: &InitializeParams) -> (Client, Abilities) {
    let options: Options = params
        .initialization_options
        .clone()
        .and_then(|options| serde_json::from_value(options).ok())
        .unwrap_or_default();
    let ClientCapabilities {
        workspace,
        text_document,
        window,
        general,
        ..
    } = params.capabilities.clone();
    let workspace = workspace.unwrap_or_default();
    let document = text_document.unwrap_or_default();
    let has_links =
        |it: Option<lsp_types::GotoCapability>| it.is_some_and(|it| it.link_support == Some(true));
    let item = document.completion.and_then(|it| it.completion_item);
    let encodings = general.and_then(|it| it.position_encodings);
    let extended = options.extended_client_capabilities;
    let is_made_for_pkl = options.render_open_file_command_in_docs || extended.is_some();
    let extended = extended.unwrap_or_default();
    let client = Client {
        // What the text is kept in, if there is a choice.
        encoding: match encodings {
            Some(it) if it.contains(&PositionEncodingKind::UTF8) => Encoding::Utf8,
            _ => Encoding::Utf16,
        },
        opens_files_by_command: options.render_open_file_command_in_docs,
        snippets: item.is_some_and(|it| it.snippet_support == Some(true)),
        versioned_edits: workspace
            .workspace_edit
            .is_some_and(|it| it.document_changes == Some(true)),
        copies: (!is_made_for_pkl).then(|| Copies::new(cache_directory("pkl-ls-rs"))),
    };
    let watches_files = workspace.did_change_watched_files;
    let abilities = Abilities {
        links_definitions: has_links(document.definition),
        links_declarations: has_links(document.declaration),
        links_type_definitions: has_links(document.type_definition),
        has_configuration: workspace.configuration == Some(true),
        registers_configuration: workspace
            .did_change_configuration
            .is_some_and(|it| it.dynamic_registration == Some(true)),
        watches_files: watches_files.is_some_and(|it| it.dynamic_registration == Some(true)),
        shows_progress: window.is_some_and(|it| it.work_done_progress == Some(true)),
        refreshes_tokens: workspace
            .semantic_tokens
            .is_some_and(|it| it.refresh_support == Some(true)),
        refreshes_hints: workspace
            .inlay_hint
            .is_some_and(|it| it.refresh_support == Some(true)),
        opens_settings: extended.actionable_runtime_notifications && extended.pkl_configure_command,
        has_commands: is_made_for_pkl,
    };
    (client, abilities)
}

/// What the server can do, as `initialize` is answered with.
pub fn capabilities(client: &Client, abilities: &Abilities) -> Value {
    let capabilities = ServerCapabilities {
        position_encoding: Some(match client.encoding {
            Encoding::Utf8 => PositionEncodingKind::UTF8,
            Encoding::Utf16 => PositionEncodingKind::UTF16,
            Encoding::Utf32 => PositionEncodingKind::UTF32,
        }),
        text_document_sync: Some(TextDocumentSyncCapability::Options(
            TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(TextDocumentSyncKind::INCREMENTAL),
                save: Some(TextDocumentSyncSaveOptions::Supported(true)),
                ..TextDocumentSyncOptions::default()
            },
        )),
        completion_provider: Some(CompletionOptions {
            resolve_provider: Some(true),
            trigger_characters: Some([".", "/", "\"", ":", "@"].map(str::to_owned).into()),
            ..CompletionOptions::default()
        }),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        signature_help_provider: Some(SignatureHelpOptions {
            trigger_characters: Some(vec!["(".into(), ",".into()]),
            ..SignatureHelpOptions::default()
        }),
        declaration_provider: Some(DeclarationCapability::Simple(true)),
        definition_provider: Some(OneOf::Left(true)),
        type_definition_provider: Some(TypeDefinitionProviderCapability::Simple(true)),
        implementation_provider: Some(ImplementationProviderCapability::Simple(true)),
        references_provider: Some(OneOf::Left(true)),
        document_highlight_provider: Some(OneOf::Left(true)),
        document_symbol_provider: Some(OneOf::Left(true)),
        workspace_symbol_provider: Some(OneOf::Left(true)),
        code_action_provider: Some(
            CodeActionOptions {
                code_action_kinds: Some(vec![CodeActionKind::QUICKFIX]),
                ..CodeActionOptions::default()
            }
            .into(),
        ),
        document_formatting_provider: Some(OneOf::Left(true)),
        document_range_formatting_provider: Some(OneOf::Left(true)),
        rename_provider: Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: WorkDoneProgressOptions::default(),
        })),
        document_link_provider: Some(DocumentLinkOptions {
            resolve_provider: None,
            work_done_progress_options: WorkDoneProgressOptions::default(),
        }),
        folding_range_provider: Some(FoldingRangeProviderCapability::Simple(true)),
        selection_range_provider: Some(SelectionRangeProviderCapability::Simple(true)),
        call_hierarchy_provider: Some(CallHierarchyServerCapability::Simple(true)),
        inlay_hint_provider: Some(OneOf::Left(true)),
        semantic_tokens_provider: Some(
            SemanticTokensOptions {
                legend: legend(),
                range: Some(true),
                full: Some(SemanticTokensFullOptions::Bool(true)),
                ..SemanticTokensOptions::default()
            }
            .into(),
        ),
        execute_command_provider: (!abilities.has_commands).then(|| ExecuteCommandOptions {
            commands: vec![SYNC_PROJECTS.into(), DOWNLOAD_PACKAGE.into()],
            ..ExecuteCommandOptions::default()
        }),
        workspace: Some(WorkspaceServerCapabilities {
            workspace_folders: Some(WorkspaceFoldersServerCapabilities {
                supported: Some(true),
                change_notifications: Some(OneOf::Left(true)),
            }),
            file_operations: Some(WorkspaceFileOperationsServerCapabilities {
                will_rename: Some(FileOperationRegistrationOptions {
                    filters: vec![
                        moves("**/*.pkl", FileOperationPatternKind::File),
                        moves("**", FileOperationPatternKind::Folder),
                    ],
                }),
                ..WorkspaceFileOperationsServerCapabilities::default()
            }),
        }),
        ..ServerCapabilities::default()
    };
    let mut capabilities =
        serde_json::to_value(capabilities).expect("capabilities are made of strings and flags");
    // `lsp-types` has the requests for this but not the capability.
    capabilities["typeHierarchyProvider"] = true.into();
    capabilities
}

fn moves(glob: &str, kind: FileOperationPatternKind) -> FileOperationFilter {
    FileOperationFilter {
        scheme: Some("file".into()),
        pattern: FileOperationPattern {
            glob: glob.into(),
            matches: Some(kind),
            options: None,
        },
    }
}
