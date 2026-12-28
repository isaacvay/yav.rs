//! `tower-lsp-server`-backed LSP transport for `.yav` and `.rs` `rsx!` files (`feature = "lsp-tower"`).
//!
//! Uses `tower-lsp-server` (the actively maintained `tower 0.5` successor to
//! `tower-lsp 0.20`) while reusing the completion catalog and diagnostics from
//! [`crate::lsp`].

#![cfg(feature = "lsp-tower")]

use tower_lsp_server::jsonrpc::Result;
use tower_lsp_server::ls_types::{
    CompletionItem, CompletionItemKind, CompletionOptions, CompletionParams, CompletionResponse,
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, Documentation, GotoDefinitionParams,
    GotoDefinitionResponse, Hover, HoverContents, HoverParams, HoverProviderCapability,
    InitializeParams, InitializeResult, InitializedParams, Location, MarkupContent, MarkupKind,
    MessageType, OneOf, ServerCapabilities, ServerInfo, TextDocumentSyncCapability,
    TextDocumentSyncKind,
};
use tower_lsp_server::{Client, LanguageServer, LspService, Server};

use crate::lsp::{analyze_document_diagnostics, handle_lsp_message};

/// `tower-lsp-server` backend powering `yav lsp --tower`.
pub struct YavTowerLsp {
    client: Client,
}

impl YavTowerLsp {
    #[must_use]
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    async fn publish_diagnostics_for(&self, uri: tower_lsp_server::ls_types::Uri, text: &str) {
        let raw_diags = analyze_document_diagnostics(text);
        let diags = raw_diags
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect();
        self.client.publish_diagnostics(uri, diags, None).await;
    }
}

impl LanguageServer for YavTowerLsp {
    async fn initialize(&self, _: InitializeParams) -> Result<InitializeResult> {
        Ok(InitializeResult {
            server_info: Some(ServerInfo {
                name: "yav-lsp (tower-lsp-server)".to_string(),
                version: Some(env!("CARGO_PKG_VERSION").to_string()),
            }),
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::FULL,
                )),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                definition_provider: Some(OneOf::Left(true)),
                completion_provider: Some(CompletionOptions {
                    trigger_characters: Some(vec![
                        ":".to_string(),
                        "<".to_string(),
                        "\"".to_string(),
                    ]),
                    ..Default::default()
                }),
                ..Default::default()
            },
            offset_encoding: None,
        })
    }

    async fn initialized(&self, _: InitializedParams) {
        self.client
            .log_message(MessageType::INFO, "yav-lsp (tower-lsp-server) ready")
            .await;
    }

    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        self.publish_diagnostics_for(params.text_document.uri, &params.text_document.text)
            .await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        if let Some(change) = params.content_changes.into_iter().last() {
            self.publish_diagnostics_for(params.text_document.uri, &change.text)
                .await;
        }
    }

    async fn completion(&self, _: CompletionParams) -> Result<Option<CompletionResponse>> {
        let req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "textDocument/completion",
            "params": {}
        });
        let items: Vec<CompletionItem> = handle_lsp_message(&req)
            .and_then(|resp| resp.get("result").cloned())
            .and_then(|res| res.get("items").cloned())
            .and_then(|arr| arr.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| {
                let label = item.get("label")?.as_str()?.to_string();
                let detail = item
                    .get("detail")
                    .and_then(|d| d.as_str())
                    .map(str::to_string);
                Some(CompletionItem {
                    label,
                    kind: Some(CompletionItemKind::PROPERTY),
                    detail: detail.clone(),
                    documentation: detail.map(Documentation::String),
                    ..Default::default()
                })
            })
            .collect();
        Ok(Some(CompletionResponse::Array(items)))
    }

    async fn hover(&self, _: HoverParams) -> Result<Option<Hover>> {
        Ok(Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: "**Yav.rs LSP** (`tower-lsp-server`) — supports `yav:*` directives, `yav-ui` components, Tailwind utilities, and frontmatter diagnostics.".to_string(),
            }),
            range: None,
        }))
    }

    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> Result<Option<GotoDefinitionResponse>> {
        let pos = params.text_document_position_params.position;
        let uri_str = params
            .text_document_position_params
            .text_document
            .uri
            .to_string();
        let req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "textDocument/definition",
            "params": {
                "textDocument": { "uri": uri_str },
                "position": { "line": pos.line, "character": pos.character }
            }
        });
        let Some(locations) = handle_lsp_message(&req)
            .and_then(|resp| resp.get("result").cloned())
            .filter(|v| !v.is_null())
            .and_then(|arr| serde_json::from_value::<Vec<Location>>(arr).ok())
        else {
            return Ok(None);
        };
        Ok(Some(GotoDefinitionResponse::Array(locations)))
    }
}

/// Start the async `tower-lsp-server` JSON-RPC loop over stdio.
pub async fn run_tower_lsp() {
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    let (service, socket) = LspService::new(YavTowerLsp::new);
    Server::new(stdin, stdout, socket).serve(service).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tower_lsp_reuses_core_diagnostics() {
        let diags = analyze_document_diagnostics("---\ntitle: broken\n");
        assert!(!diags.is_empty());
        let parsed: std::result::Result<tower_lsp_server::ls_types::Diagnostic, _> =
            serde_json::from_value(diags[0].clone());
        assert!(parsed.is_ok());
    }
}
