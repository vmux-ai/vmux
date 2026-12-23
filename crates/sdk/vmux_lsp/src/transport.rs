use std::any::Any;
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use bevy_ecs::prelude::*;
use lsp_types::ServerCapabilities;
use serde_json::Value;

pub type PendingReplies = Arc<Mutex<HashMap<i64, crossbeam_channel::Sender<Value>>>>;

pub struct WireReply {
    pub(crate) id: i64,
    pub(crate) receiver: crossbeam_channel::Receiver<Value>,
}

impl WireReply {
    pub fn new(id: i64, receiver: crossbeam_channel::Receiver<Value>) -> Self {
        Self { id, receiver }
    }
}

#[derive(Clone)]
pub struct TransportHandle {
    outgoing: crossbeam_channel::Sender<Value>,
    pending: PendingReplies,
    next_id: Arc<AtomicI64>,
    capabilities: Arc<ServerCapabilities>,
    exited: Arc<AtomicBool>,
    _guard: Option<Arc<dyn Any + Send + Sync>>,
}

impl TransportHandle {
    pub fn new(
        outgoing: crossbeam_channel::Sender<Value>,
        pending: PendingReplies,
        next_id: Arc<AtomicI64>,
        capabilities: ServerCapabilities,
        exited: Arc<AtomicBool>,
        guard: Option<Arc<dyn Any + Send + Sync>>,
    ) -> Self {
        Self {
            outgoing,
            pending,
            next_id,
            capabilities: Arc::new(capabilities),
            exited,
            _guard: guard,
        }
    }

    pub fn request(&self, method: &str, params: Value) -> WireReply {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = crossbeam_channel::unbounded();
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id, sender);
        if self
            .outgoing
            .send(serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params,
            }))
            .is_err()
        {
            self.pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&id);
        }
        WireReply::new(id, receiver)
    }

    pub fn notify(&self, method: &str, params: Value) {
        let _ = self.outgoing.send(serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }));
    }

    pub fn cancel(&self, id: i64) {
        let removed = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&id)
            .is_some();
        if removed {
            self.notify("$/cancelRequest", serde_json::json!({ "id": id }));
        }
    }

    pub fn capabilities(&self) -> &ServerCapabilities {
        &self.capabilities
    }

    pub fn exited(&self) -> bool {
        self.exited.load(Ordering::Acquire)
    }

    pub fn provides(&self, method: &str) -> bool {
        Capabilities::new(self.capabilities()).provides(method)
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

#[derive(Component, Clone)]
pub struct Transport {
    pub identity: uuid::Uuid,
    handle: TransportHandle,
}

impl Transport {
    pub fn new(handle: TransportHandle) -> Self {
        Self::with_identity(handle, uuid::Uuid::new_v4())
    }

    pub fn with_identity(handle: TransportHandle, identity: uuid::Uuid) -> Self {
        Self { identity, handle }
    }
}

impl Deref for Transport {
    type Target = TransportHandle;

    fn deref(&self) -> &Self::Target {
        &self.handle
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
