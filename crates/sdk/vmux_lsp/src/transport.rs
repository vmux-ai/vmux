use std::sync::Arc;

use bevy_ecs::prelude::*;
use lsp_types::ServerCapabilities;
use serde_json::Value;

pub struct WireReply {
    pub(crate) id: i64,
    pub(crate) receiver: crossbeam_channel::Receiver<Value>,
}

impl WireReply {
    pub fn new(id: i64, receiver: crossbeam_channel::Receiver<Value>) -> Self {
        Self { id, receiver }
    }
}

pub trait TransportIo: Send + Sync + 'static {
    fn request(&self, method: &str, params: Value) -> WireReply;
    fn notify(&self, method: &str, params: Value);
    fn cancel(&self, id: i64);
    fn capabilities(&self) -> &ServerCapabilities;
    fn exited(&self) -> bool;
}

#[derive(Component, Clone)]
pub struct Transport {
    pub identity: uuid::Uuid,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    io: Arc<dyn TransportIo>,
}

impl Transport {
    pub fn new(transport: impl TransportIo) -> Self {
        Self::with_identity(transport, uuid::Uuid::new_v4())
    }

    pub fn with_identity(transport: impl TransportIo, identity: uuid::Uuid) -> Self {
        Self {
            identity,
            io: Arc::new(transport),
        }
    }
}

pub struct TransportClient<'a>(pub &'a Transport);

impl TransportClient<'_> {
    pub fn capabilities(&self) -> &ServerCapabilities {
        self.0.io.capabilities()
    }

    pub fn request(&self, method: &str, params: Value) -> WireReply {
        self.0.io.request(method, params)
    }

    pub(crate) fn cancel(&self, id: i64) {
        self.0.io.cancel(id);
    }

    pub fn provides(&self, method: &str) -> bool {
        Capabilities::new(self.capabilities()).provides(method)
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.0.io.notify(method, params);
    }

    pub fn exited(&self) -> bool {
        self.0.io.exited()
    }

    pub fn did_open(&self, uri: &str, language: &str, version: i32, text: &str) {
        self.notify(
            "textDocument/didOpen",
            serde_json::json!({ "textDocument": { "uri": uri, "languageId": language, "version": version, "text": text } }),
        );
    }

    pub fn did_change(&self, uri: &str, version: i32, text: &str) {
        self.notify(
            "textDocument/didChange",
            serde_json::json!({ "textDocument": { "uri": uri, "version": version }, "contentChanges": [{ "text": text }] }),
        );
    }

    pub fn did_close(&self, uri: &str) {
        self.notify(
            "textDocument/didClose",
            serde_json::json!({ "textDocument": { "uri": uri } }),
        );
    }
}

pub struct Capabilities<'a>(&'a ServerCapabilities);

impl<'a> Capabilities<'a> {
    pub fn new(capabilities: &'a ServerCapabilities) -> Self {
        Self(capabilities)
    }

    pub fn provides(&self, method: &str) -> bool {
        let caps = self.0;
        match method {
            "textDocument/hover" => match &caps.hover_provider {
                Some(lsp_types::HoverProviderCapability::Simple(yes)) => *yes,
                Some(_) => true,
                None => false,
            },
            "textDocument/foldingRange" => match &caps.folding_range_provider {
                Some(lsp_types::FoldingRangeProviderCapability::Simple(yes)) => *yes,
                Some(_) => true,
                None => false,
            },
            "textDocument/codeAction" => match &caps.code_action_provider {
                Some(lsp_types::CodeActionProviderCapability::Simple(yes)) => *yes,
                Some(_) => true,
                None => false,
            },
            "textDocument/semanticTokens/full" => {
                let full = match &caps.semantic_tokens_provider {
                    Some(lsp_types::SemanticTokensServerCapabilities::SemanticTokensOptions(
                        options,
                    )) => &options.full,
                    Some(
                        lsp_types::SemanticTokensServerCapabilities::SemanticTokensRegistrationOptions(
                            options,
                        ),
                    ) => &options.semantic_tokens_options.full,
                    None => return false,
                };
                matches!(
                    full,
                    Some(
                        lsp_types::SemanticTokensFullOptions::Bool(true)
                            | lsp_types::SemanticTokensFullOptions::Delta { .. }
                    )
                )
            }
            "textDocument/completion" => caps.completion_provider.is_some(),
            "textDocument/definition" => Self::offered(&caps.definition_provider),
            "textDocument/declaration" => match &caps.declaration_provider {
                Some(lsp_types::DeclarationCapability::Simple(enabled)) => *enabled,
                Some(_) => true,
                None => false,
            },
            "textDocument/typeDefinition" => match &caps.type_definition_provider {
                Some(lsp_types::TypeDefinitionProviderCapability::Simple(enabled)) => *enabled,
                Some(_) => true,
                None => false,
            },
            "textDocument/implementation" => match &caps.implementation_provider {
                Some(lsp_types::ImplementationProviderCapability::Simple(enabled)) => *enabled,
                Some(_) => true,
                None => false,
            },
            "textDocument/references" => Self::offered(&caps.references_provider),
            "textDocument/documentSymbol" => Self::offered(&caps.document_symbol_provider),
            "textDocument/rename" => Self::offered(&caps.rename_provider),
            "textDocument/formatting" => Self::offered(&caps.document_formatting_provider),
            "textDocument/rangeFormatting" => {
                Self::offered(&caps.document_range_formatting_provider)
            }
            _ => true,
        }
    }

    fn offered<T>(provider: &Option<lsp_types::OneOf<bool, T>>) -> bool {
        match provider {
            Some(lsp_types::OneOf::Left(yes)) => *yes,
            Some(lsp_types::OneOf::Right(_)) => true,
            None => false,
        }
    }
}
