use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bevy_ecs::prelude::*;
use lsp_types::ServerCapabilities;
use serde_json::Value;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};

pub struct PendingReplyEntry {
    pub id: i64,
    pub sender: mpsc::SyncSender<Value>,
    pub active: Arc<AtomicBool>,
}

#[derive(Clone, Debug)]
pub struct PendingReplies {
    pub register: ChannelSender<PendingReplyEntry>,
    pub cancel: ChannelSender<i64>,
    _keepalive: Option<Arc<PendingReplyInbox>>,
}

#[derive(Debug)]
pub struct PendingReplyInbox {
    pub register: ChannelReceiver<PendingReplyEntry>,
    pub cancel: ChannelReceiver<i64>,
}

pub struct PendingReplyChannel {
    pub sender: PendingReplies,
    pub inbox: PendingReplyInbox,
}

impl Default for PendingReplyChannel {
    fn default() -> Self {
        let (register, register_rx) = ChannelSender::unbounded();
        let (cancel, cancel_rx) = ChannelSender::unbounded();
        Self {
            sender: PendingReplies {
                register,
                cancel,
                _keepalive: None,
            },
            inbox: PendingReplyInbox {
                register: register_rx.0,
                cancel: cancel_rx.0,
            },
        }
    }
}

impl Default for PendingReplies {
    fn default() -> Self {
        let channel = PendingReplyChannel::default();
        Self {
            register: channel.sender.register,
            cancel: channel.sender.cancel,
            _keepalive: Some(Arc::new(channel.inbox)),
        }
    }
}

pub struct WireReply {
    pub(crate) id: i64,
    pub(crate) active: Arc<AtomicBool>,
    pub(crate) receiver: Mutex<mpsc::Receiver<Value>>,
}

pub(crate) struct CancelledWireRequest;

impl From<(&TransportHandle, i64, &AtomicBool)> for CancelledWireRequest {
    fn from((handle, id, active): (&TransportHandle, i64, &AtomicBool)) -> Self {
        if active.swap(false, Ordering::AcqRel) {
            let _ = handle.pending.cancel.send(id);
            let _ = handle.outgoing.try_send(serde_json::json!({
                "jsonrpc": "2.0",
                "method": "$/cancelRequest",
                "params": { "id": id },
            }));
        }
        Self
    }
}

#[derive(Clone)]
pub struct TransportHandle {
    outgoing: mpsc::SyncSender<Value>,
    pending: PendingReplies,
    next_id: Arc<AtomicI64>,
    capabilities: Arc<ServerCapabilities>,
    pub(crate) exited: Arc<AtomicBool>,
    _guard: Option<Arc<dyn Send + Sync>>,
}

impl
    From<(
        mpsc::SyncSender<Value>,
        PendingReplies,
        Arc<AtomicI64>,
        ServerCapabilities,
        Arc<AtomicBool>,
        Option<Arc<dyn Send + Sync>>,
    )> for TransportHandle
{
    fn from(
        (outgoing, pending, next_id, capabilities, exited, guard): (
            mpsc::SyncSender<Value>,
            PendingReplies,
            Arc<AtomicI64>,
            ServerCapabilities,
            Arc<AtomicBool>,
            Option<Arc<dyn Send + Sync>>,
        ),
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
}

impl AsRef<ServerCapabilities> for TransportHandle {
    fn as_ref(&self) -> &ServerCapabilities {
        &self.capabilities
    }
}

impl From<(&TransportHandle, &str, Value)> for WireReply {
    fn from((handle, method, params): (&TransportHandle, &str, Value)) -> Self {
        let id = handle.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = mpsc::sync_channel(1);
        let active = Arc::new(AtomicBool::new(true));
        let _ = handle.pending.register.send(PendingReplyEntry {
            id,
            sender,
            active: Arc::clone(&active),
        });
        if handle
            .outgoing
            .try_send(serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params,
            }))
            .is_err()
        {
            active.store(false, Ordering::Release);
            let _ = handle.pending.cancel.send(id);
        }
        Self {
            id,
            active,
            receiver: Mutex::new(receiver),
        }
    }
}

pub struct MethodProvided(pub bool);

impl From<(&TransportHandle, &str)> for MethodProvided {
    fn from((handle, method): (&TransportHandle, &str)) -> Self {
        Self::from((Capabilities(handle.as_ref()), method))
    }
}

pub struct WireNotificationSent;

impl From<(&TransportHandle, &str, &str, i32, &str)> for WireNotificationSent {
    fn from(
        (handle, uri, language, version, text): (&TransportHandle, &str, &str, i32, &str),
    ) -> Self {
        let _ = handle.outgoing.try_send(serde_json::json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": uri, "languageId": language, "version": version, "text": text } },
        }));
        Self
    }
}

impl From<(&TransportHandle, &str, i32, &str)> for WireNotificationSent {
    fn from((handle, uri, version, text): (&TransportHandle, &str, i32, &str)) -> Self {
        let _ = handle.outgoing.try_send(serde_json::json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": { "textDocument": { "uri": uri, "version": version }, "contentChanges": [{ "text": text }] },
        }));
        Self
    }
}

impl From<(&TransportHandle, &str)> for WireNotificationSent {
    fn from((handle, uri): (&TransportHandle, &str)) -> Self {
        let _ = handle.outgoing.try_send(serde_json::json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didClose",
            "params": { "textDocument": { "uri": uri } },
        }));
        Self
    }
}

#[derive(Component, Clone)]
pub struct Transport {
    pub identity: uuid::Uuid,
    pub handle: TransportHandle,
}

impl From<TransportHandle> for Transport {
    fn from(handle: TransportHandle) -> Self {
        Self {
            identity: uuid::Uuid::new_v4(),
            handle,
        }
    }
}

impl Deref for Transport {
    type Target = TransportHandle;

    fn deref(&self) -> &Self::Target {
        &self.handle
    }
}

pub struct Capabilities<'a>(pub &'a ServerCapabilities);

impl From<(Capabilities<'_>, &str)> for MethodProvided {
    fn from((Capabilities(caps), method): (Capabilities<'_>, &str)) -> Self {
        let provided = match method {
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
                    None => return Self(false),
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
            "textDocument/definition" => matches!(
                caps.definition_provider,
                Some(lsp_types::OneOf::Left(true) | lsp_types::OneOf::Right(_))
            ),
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
            "textDocument/references" => matches!(
                caps.references_provider,
                Some(lsp_types::OneOf::Left(true) | lsp_types::OneOf::Right(_))
            ),
            "textDocument/documentSymbol" => matches!(
                caps.document_symbol_provider,
                Some(lsp_types::OneOf::Left(true) | lsp_types::OneOf::Right(_))
            ),
            "textDocument/rename" => matches!(
                caps.rename_provider,
                Some(lsp_types::OneOf::Left(true) | lsp_types::OneOf::Right(_))
            ),
            "textDocument/formatting" => matches!(
                caps.document_formatting_provider,
                Some(lsp_types::OneOf::Left(true) | lsp_types::OneOf::Right(_))
            ),
            "textDocument/rangeFormatting" => matches!(
                caps.document_range_formatting_provider,
                Some(lsp_types::OneOf::Left(true) | lsp_types::OneOf::Right(_))
            ),
            _ => true,
        };
        Self(provided)
    }
}
