use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;
use tower_lsp_server::jsonrpc::Result;
use tower_lsp_server::ls_types::*;
use tower_lsp_server::{Client, LanguageServer};

use crate::code_actions::MpCodeActions;
use crate::completion::MpCompleter;
use crate::definition::MpDefinition;
use crate::diagnostics::MpDiagnostics;
use crate::folding::MpFoldingRanges;
use crate::formatting::MpFormatting;
use crate::hover::MpHover;
use crate::inlay_hint::MpInlayHints;
use crate::rename::MpRename;
use crate::signature_help::MpSignatureHelp;
use crate::symbols::MpSymbols;

#[derive(Debug)]
pub struct MpLanguageServer {
    client: Client,
    documents: Arc<RwLock<HashMap<String, String>>>,
    workspace_roots: Arc<RwLock<Vec<PathBuf>>>,
    completer: MpCompleter,
    diagnostics: MpDiagnostics,
    hover: MpHover,
    inlay_hints: MpInlayHints,
    symbols: MpSymbols,
    definition: MpDefinition,
    code_actions: MpCodeActions,
    rename: MpRename,
    signature_help: MpSignatureHelp,
    formatting: MpFormatting,
    folding: MpFoldingRanges,
}

impl MpLanguageServer {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            documents: Arc::new(RwLock::new(HashMap::new())),
            workspace_roots: Arc::new(RwLock::new(Vec::new())),
            completer: MpCompleter::new(),
            diagnostics: MpDiagnostics::new(),
            hover: MpHover::new(),
            inlay_hints: MpInlayHints::new(),
            symbols: MpSymbols::new(),
            definition: MpDefinition::new(),
            code_actions: MpCodeActions::new(),
            rename: MpRename::new(),
            signature_help: MpSignatureHelp::new(),
            formatting: MpFormatting::new(),
            folding: MpFoldingRanges::new(),
        }
    }
}

impl MpLanguageServer {
    async fn publish_with_importers(
        &self,
        changed_uri: &str,
        content: &str,
        documents: &HashMap<String, String>,
    ) {
        self.diagnostics
            .publish(&self.client, changed_uri, content, documents)
            .await;
        self.publish_importers_of(changed_uri, documents).await;
    }

    async fn publish_importers_of(&self, changed_uri: &str, documents: &HashMap<String, String>) {
        let Some(target) = changed_uri
            .parse::<Uri>()
            .ok()
            .and_then(|uri| uri.to_file_path().map(|path| path.into_owned()))
            .and_then(|path| path.canonicalize().ok())
        else {
            return;
        };
        for (uri, content) in documents {
            if uri == changed_uri {
                continue;
            }
            if crate::modules::document_import_paths(content, uri)
                .iter()
                .any(|path| path == &target)
            {
                self.diagnostics
                    .publish(&self.client, uri, content, documents)
                    .await;
            }
        }
    }
}

impl LanguageServer for MpLanguageServer {
    async fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
        let mut roots = Vec::new();
        if let Some(folders) = params.workspace_folders {
            for folder in folders {
                if let Some(path) = folder.uri.to_file_path() {
                    roots.push(path.into_owned());
                }
            }
        }
        #[allow(deprecated)]
        if roots.is_empty()
            && let Some(root_uri) = params.root_uri
            && let Some(path) = root_uri.to_file_path()
        {
            roots.push(path.into_owned());
        }
        *self.workspace_roots.write().await = roots;
        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::INCREMENTAL,
                )),
                completion_provider: Some(CompletionOptions {
                    resolve_provider: Some(false),
                    trigger_characters: Some(vec![
                        ".".to_string(),
                        ":".to_string(),
                        "(".to_string(),
                        ",".to_string(),
                        "\"".to_string(),
                        "[".to_string(),
                    ]),
                    ..Default::default()
                }),
                inlay_hint_provider: Some(OneOf::Left(true)),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                document_highlight_provider: Some(OneOf::Left(true)),
                document_link_provider: Some(DocumentLinkOptions {
                    resolve_provider: Some(false),
                    work_done_progress_options: Default::default(),
                }),
                folding_range_provider: Some(FoldingRangeProviderCapability::Simple(true)),
                document_symbol_provider: Some(OneOf::Left(true)),
                workspace: Some(WorkspaceServerCapabilities {
                    workspace_folders: Some(WorkspaceFoldersServerCapabilities {
                        supported: Some(true),
                        change_notifications: Some(OneOf::Left(true)),
                    }),
                    file_operations: None,
                }),
                definition_provider: Some(OneOf::Left(true)),
                references_provider: Some(OneOf::Left(true)),
                workspace_symbol_provider: Some(OneOf::Left(true)),
                document_formatting_provider: Some(OneOf::Left(true)),
                document_range_formatting_provider: Some(OneOf::Left(true)),
                code_action_provider: Some(CodeActionProviderCapability::Simple(true)),
                signature_help_provider: Some(SignatureHelpOptions {
                    trigger_characters: Some(vec!["(".to_string(), ",".to_string()]),
                    retrigger_characters: Some(vec![",".to_string()]),
                    ..Default::default()
                }),
                rename_provider: Some(OneOf::Right(RenameOptions {
                    prepare_provider: Some(true),
                    work_done_progress_options: Default::default(),
                })),
                ..Default::default()
            },
            ..Default::default()
        })
    }

    async fn initialized(&self, _params: InitializedParams) {
        self.client
            .log_message(MessageType::INFO, "MP Language Server initialized!")
            .await;
    }

    async fn did_change_workspace_folders(&self, params: DidChangeWorkspaceFoldersParams) {
        let removed: HashSet<PathBuf> = params
            .event
            .removed
            .into_iter()
            .filter_map(|folder| folder.uri.to_file_path().map(|path| path.into_owned()))
            .map(|path| path.canonicalize().unwrap_or(path))
            .collect();
        let mut roots = self.workspace_roots.write().await;
        if !removed.is_empty() {
            roots.retain(|root| {
                !removed.contains(&root.canonicalize().unwrap_or_else(|_| root.clone()))
            });
        }
        for folder in params.event.added {
            if let Some(path) = folder.uri.to_file_path() {
                let path = path.into_owned();
                if !roots.contains(&path) {
                    roots.push(path);
                }
            }
        }
    }

    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let uri = params.text_document.uri.to_string();
        let content = params.text_document.text;

        {
            let mut docs = self.documents.write().await;
            docs.insert(uri.clone(), content.clone());
        }

        let documents = self.documents.read().await.clone();
        self.publish_with_importers(&uri, &content, &documents)
            .await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let uri = params.text_document.uri.to_string();
        if params.content_changes.is_empty() {
            return;
        }
        let content = {
            let mut docs = self.documents.write().await;
            let previous = docs.remove(&uri).unwrap_or_default();
            let content = crate::shared::apply_content_changes(previous, &params.content_changes);
            docs.insert(uri.clone(), content.clone());
            content
        };

        let documents = self.documents.read().await.clone();
        self.publish_with_importers(&uri, &content, &documents)
            .await;
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        let uri = params.text_document.uri.to_string();
        let documents = {
            let mut docs = self.documents.write().await;
            docs.remove(&uri);
            docs.clone()
        };
        if let Ok(parsed_uri) = uri.parse() {
            self.client
                .publish_diagnostics(parsed_uri, Vec::new(), None)
                .await;
        }
        self.publish_importers_of(&uri, &documents).await;
    }

    async fn did_change_watched_files(&self, params: DidChangeWatchedFilesParams) {
        if !params
            .changes
            .iter()
            .any(|change| change.uri.as_str().ends_with(".mp"))
        {
            return;
        }
        // Imported module files may have changed on disk; revalidate all open
        // documents so MP017/MP018 diagnostics stay fresh.
        let documents = self.documents.read().await.clone();
        for (uri, content) in &documents {
            self.diagnostics
                .publish(&self.client, uri, content, &documents)
                .await;
        }
    }

    async fn completion(&self, params: CompletionParams) -> Result<Option<CompletionResponse>> {
        let uri = params.text_document_position.text_document.uri.to_string();
        let position = params.text_document_position.position;

        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");

        let items =
            self.completer
                .complete_with_uri_and_documents(content, position, Some(&uri), &docs);
        Ok(Some(CompletionResponse::Array(items)))
    }

    async fn hover(&self, params: HoverParams) -> Result<Option<Hover>> {
        let uri = params
            .text_document_position_params
            .text_document
            .uri
            .to_string();
        let position = params.text_document_position_params.position;

        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");

        Ok(self.hover.hover_with_uri(content, position, Some(&uri)))
    }

    async fn folding_range(&self, params: FoldingRangeParams) -> Result<Option<Vec<FoldingRange>>> {
        let uri = params.text_document.uri.to_string();
        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");
        Ok(Some(self.folding.folding_ranges(content)))
    }

    async fn document_link(&self, params: DocumentLinkParams) -> Result<Option<Vec<DocumentLink>>> {
        let uri = params.text_document.uri.to_string();
        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");
        Ok(Some(crate::modules::document_links(content, &uri)))
    }

    async fn document_highlight(
        &self,
        params: DocumentHighlightParams,
    ) -> Result<Option<Vec<DocumentHighlight>>> {
        let uri = params
            .text_document_position_params
            .text_document
            .uri
            .to_string();
        let position = params.text_document_position_params.position;
        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");
        Ok(self
            .rename
            .document_highlights(content, position, &uri, &docs))
    }

    async fn document_symbol(
        &self,
        params: DocumentSymbolParams,
    ) -> Result<Option<DocumentSymbolResponse>> {
        let uri = params.text_document.uri.to_string();

        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");

        Ok(Some(DocumentSymbolResponse::Nested(
            self.symbols.symbols(content),
        )))
    }

    async fn symbol(
        &self,
        params: WorkspaceSymbolParams,
    ) -> Result<Option<WorkspaceSymbolResponse>> {
        let (docs, roots) = {
            let docs = self.documents.read().await.clone();
            let roots = self.workspace_roots.read().await.clone();
            (docs, roots)
        };
        let items = self
            .symbols
            .workspace_symbols_in_roots(&docs, &roots, &params.query);
        Ok(Some(WorkspaceSymbolResponse::Flat(items)))
    }

    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> Result<Option<GotoDefinitionResponse>> {
        let uri = params
            .text_document_position_params
            .text_document
            .uri
            .to_string();
        let position = params.text_document_position_params.position;

        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");

        Ok(self
            .definition
            .goto_definition_workspace(content, position, &uri, &docs))
    }

    async fn references(&self, params: ReferenceParams) -> Result<Option<Vec<Location>>> {
        let uri = params.text_document_position.text_document.uri.to_string();
        let position = params.text_document_position.position;

        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");

        Ok(self
            .definition
            .references_workspace(content, position, &uri, &docs))
    }

    async fn code_action(&self, params: CodeActionParams) -> Result<Option<CodeActionResponse>> {
        let uri = params.text_document.uri.to_string();
        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");
        let (diagnostics, _) =
            self.diagnostics
                .analyze_with_uri_and_documents(content, Some(&uri), &docs);
        let range = params.range;
        let relevant: Vec<Diagnostic> = diagnostics
            .into_iter()
            .filter(|d| {
                d.range.start.line <= range.end.line && d.range.end.line >= range.start.line
            })
            .collect();
        let actions = self
            .code_actions
            .code_actions_with_documents(content, &uri, &relevant, &docs);
        Ok(Some(
            actions
                .into_iter()
                .map(CodeActionOrCommand::CodeAction)
                .collect(),
        ))
    }

    async fn signature_help(&self, params: SignatureHelpParams) -> Result<Option<SignatureHelp>> {
        let uri = params
            .text_document_position_params
            .text_document
            .uri
            .to_string();
        let position = params.text_document_position_params.position;
        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");
        Ok(self.signature_help.signature_help_with_uri_and_documents(
            content,
            position,
            Some(&uri),
            &docs,
        ))
    }

    async fn rename(&self, params: RenameParams) -> Result<Option<WorkspaceEdit>> {
        let uri = params.text_document_position.text_document.uri.to_string();
        let position = params.text_document_position.position;
        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");
        Ok(self
            .rename
            .rename_workspace(content, position, &params.new_name, &uri, &docs))
    }

    async fn prepare_rename(
        &self,
        params: TextDocumentPositionParams,
    ) -> Result<Option<PrepareRenameResponse>> {
        let uri = params.text_document.uri.to_string();
        let position = params.position;
        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");
        Ok(self
            .rename
            .prepare_rename_workspace(content, position, &uri, &docs))
    }

    async fn inlay_hint(&self, params: InlayHintParams) -> Result<Option<Vec<InlayHint>>> {
        let uri = params.text_document.uri.to_string();

        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");

        let hints = self.inlay_hints.provide(content);
        Ok(Some(hints))
    }

    async fn formatting(&self, params: DocumentFormattingParams) -> Result<Option<Vec<TextEdit>>> {
        let uri = params.text_document.uri.to_string();
        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");
        Ok(self.formatting.document_formatting(content))
    }

    async fn range_formatting(
        &self,
        params: DocumentRangeFormattingParams,
    ) -> Result<Option<Vec<TextEdit>>> {
        let uri = params.text_document.uri.to_string();
        let docs = self.documents.read().await;
        let content = docs.get(&uri).map(|s| s.as_str()).unwrap_or("");
        Ok(self.formatting.range_formatting(content, params.range))
    }
}
