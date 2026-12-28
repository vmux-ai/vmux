use crate::host::highlight::HighlightScheme;
use crate::lsp::client::ServerClient;
use std::path::{Path, PathBuf};
use vmux_cef::prelude::Browsers;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::{CompletionItem, FileCodeActions};
use vmux_ecs::OperationState;
use vmux_lsp::lsp_types;
use vmux_lsp::lsp_types::GotoDefinitionResponse::*;
use vmux_lsp::lsp_types::{
    DocumentChanges, OneOf, OptionalVersionedTextDocumentIdentifier, TextDocumentEdit,
};
use vmux_path::PathIdentity;

use super::{
    DiagnosticsSet, DocumentSet, GuardedOffer, GuardedResponse, LspCodeActionRequest, LspFolds,
    LspGoto, LspManager, LspOrigin, LspPendingRequest, LspRequestOperation, LspRequestedEdit,
    LspResponseWriters, LspSemantic, ReqKind, Response,
};
use crate::host::editor::{Edit, FileView};
use crate::host::viewport::ViewportRenderRequest;

pub(super) struct RequestsPlugin;

impl Plugin for RequestsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(respond::<FileUiStateWrite>)
            .add_observer(respond::<crate::host::feedback::EditFailure>)
            .add_observer(respond::<crate::host::panel::ReferencesResult>)
            .add_observer(respond::<crate::host::panel::CompletionResult>)
            .add_observer(respond::<crate::host::editing::document::CompletionInsertRequest>)
            .add_observer(respond::<crate::host::editing::document::InsertTextRequest>)
            .add_message::<LspGoto>()
            .add_message::<LspCodeActionRequest>()
            .add_message::<LspFolds>()
            .add_message::<LspSemantic>()
            .add_message::<LspRequestedEdit>()
            .add_systems(
                Update,
                (request_code_actions, cancel_requests)
                    .chain()
                    .after(DiagnosticsSet)
                    .after(DocumentSet)
                    .after(vmux_lsp::Set::Servers)
                    .before(vmux_lsp::Set::Requests),
            )
            .add_systems(
                Update,
                (drain_requests, apply_semantic_tokens)
                    .chain()
                    .after(vmux_lsp::Set::Requests),
            );
    }
}

impl LspManager<'_, '_> {
    pub(super) fn send_doc_request(
        &self,
        entity: Entity,
        path: &Path,
        method: &str,
        line: u32,
        utf16_col: u32,
        extra: serde_json::Value,
        kind: ReqKind,
    ) -> Option<LspPendingRequest> {
        let key = self.document_key_for(entity, path)?;
        let uri = LspManager::uri_for(path)?;
        let client = self.client(key)?;
        if !client.provides(method) {
            return None;
        }
        let mut params = serde_json::json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": utf16_col },
        });
        if let (Some(obj), Some(ex)) = (params.as_object_mut(), extra.as_object()) {
            for (k, v) in ex {
                obj.insert(k.clone(), v.clone());
            }
        }
        let stamp = self.request_stamp(entity, path)?;
        let buffers = self.request_buffers(&kind, stamp.core.server);
        let request = self.lookup.request(entity, path, method, params)?;
        Some(LspPendingRequest {
            request,
            projection: LspRequestOperation {
                target: entity,
                kind,
                stamp,
            },
            buffers,
        })
    }

    pub(crate) fn hover(
        &self,
        entity: Entity,
        path: &Path,
        line: u32,
        utf16_col: u32,
        echo_col: u32,
    ) -> Option<LspPendingRequest> {
        self.send_doc_request(
            entity,
            path,
            "textDocument/hover",
            line,
            utf16_col,
            serde_json::json!({}),
            ReqKind::Hover {
                line,
                col: echo_col,
            },
        )
    }

    pub(crate) fn definition(
        &self,
        entity: Entity,
        path: &Path,
        line: u32,
        utf16_col: u32,
    ) -> Option<LspPendingRequest> {
        self.send_doc_request(
            entity,
            path,
            "textDocument/definition",
            line,
            utf16_col,
            serde_json::json!({}),
            ReqKind::Definition,
        )
    }

    pub(crate) fn declaration(
        &self,
        entity: Entity,
        path: &Path,
        line: u32,
        utf16_col: u32,
    ) -> Option<LspPendingRequest> {
        self.goto(entity, path, "textDocument/declaration", line, utf16_col)
    }

    pub(crate) fn type_definition(
        &self,
        entity: Entity,
        path: &Path,
        line: u32,
        utf16_col: u32,
    ) -> Option<LspPendingRequest> {
        self.goto(entity, path, "textDocument/typeDefinition", line, utf16_col)
    }
}

impl LspResponseWriters<'_> {
    pub(super) fn dispatch_rename(
        &mut self,
        target: Entity,
        value: &serde_json::Value,
        root: &Path,
        origin: LspOrigin,
    ) {
        let payload = value.get("result").cloned().unwrap_or_default();
        let result = if payload.is_null() {
            Err("the language server would not rename this".to_string())
        } else {
            serde_json::from_value::<lsp_types::WorkspaceEdit>(payload)
                .map_err(|e| format!("the rename could not be read: {e}"))
        };
        self.edit.write(LspRequestedEdit {
            entity: target,
            root: root.to_path_buf(),
            result,
            origin: Some(origin),
        });
    }

    pub(super) fn dispatch_code_actions(
        &self,
        target: Entity,
        value: &serde_json::Value,
        origin: LspOrigin,
        ready: bool,
        commands: &mut Commands,
    ) {
        let payload = value.get("result").cloned().unwrap_or_default();
        let offered = serde_json::from_value::<Vec<lsp_types::CodeActionOrCommand>>(payload)
            .unwrap_or_default();
        let mut titles = Vec::with_capacity(offered.len());
        for item in &offered {
            let title = match item {
                lsp_types::CodeActionOrCommand::Command(c) => c.title.clone(),
                lsp_types::CodeActionOrCommand::CodeAction(a) => a.title.clone(),
            };
            titles.push(title);
        }
        commands.queue(GuardedOffer {
            origin,
            actions: offered,
        });
        if !ready {
            return;
        }
        if titles.is_empty() {
            commands.queue(GuardedResponse {
                origin,
                event: crate::host::feedback::EditFailure::new(
                    target,
                    "no code actions here".to_string(),
                ),
            });
            return;
        }
        commands.queue(GuardedResponse {
            origin,
            event: FileUiStateWrite::from_event(
                target,
                &FileCodeActions {
                    titles,
                    selected: 0,
                },
            ),
        });
    }

    pub(super) fn dispatch_formatting(
        &mut self,
        target: Entity,
        value: &serde_json::Value,
        path: &Path,
        root: &Path,
        origin: LspOrigin,
    ) {
        if value.get("error").is_none()
            && value.get("result").is_some_and(serde_json::Value::is_null)
        {
            return;
        }
        let payload = value.get("result").cloned().unwrap_or_default();
        let result = match serde_json::from_value::<Vec<lsp_types::TextEdit>>(payload) {
            Ok(edits) if edits.is_empty() => return,
            Ok(edits) => LspResponseDecoder::one_document_edit(path, edits)
                .ok_or_else(|| format!("{} has no URI to format", path.display())),
            Err(_) => Err("the language server would not format this".to_string()),
        };
        self.edit.write(LspRequestedEdit {
            entity: target,
            root: root.to_path_buf(),
            result,
            origin: Some(origin),
        });
    }
}

pub(super) struct LspResponseDecoder<'a>(pub(super) &'a serde_json::Value);

impl LspResponseDecoder<'_> {
    pub(super) fn loc_tuple(
        uri: &lsp_types::Uri,
        pos: lsp_types::Position,
    ) -> Option<(PathBuf, u32, u32)> {
        let path = ServerClient::path_from_uri(uri.as_str())?;
        Some((path, pos.line, pos.character))
    }

    pub(super) fn parse_semantic_tokens(
        self,
        legend: Option<&crate::lsp::semantic::SemanticLegend>,
    ) -> Vec<crate::lsp::semantic::SemanticToken> {
        let (Some(legend), Some(data)) = (
            legend,
            self.0.pointer("/result/data").and_then(|d| d.as_array()),
        ) else {
            return Vec::new();
        };
        let data: Vec<u32> = data
            .iter()
            .filter_map(|n| n.as_u64().and_then(|n| u32::try_from(n).ok()))
            .collect();
        Vec::from(crate::lsp::semantic::DeltaTokens {
            legend,
            data: &data,
        })
    }

    pub(super) fn one_document_edit(
        path: &Path,
        edits: Vec<lsp_types::TextEdit>,
    ) -> Option<lsp_types::WorkspaceEdit> {
        let uri: lsp_types::Uri = LspManager::uri_for(path)?.parse().ok()?;
        let text_document = OptionalVersionedTextDocumentIdentifier { uri, version: None };
        let edits = edits.into_iter().map(OneOf::Left).collect();
        let edits = vec![TextDocumentEdit {
            text_document,
            edits,
        }];
        Some(lsp_types::WorkspaceEdit {
            document_changes: Some(DocumentChanges::Edits(edits)),
            ..Default::default()
        })
    }

    pub(super) fn parse_definition(self) -> Option<(PathBuf, u32, u32)> {
        let result = self.0.get("result").filter(|v| !v.is_null())?;
        match serde_json::from_value::<lsp_types::GotoDefinitionResponse>(result.clone()).ok()? {
            Scalar(l) => Self::loc_tuple(&l.uri, l.range.start),
            Array(ls) => ls
                .into_iter()
                .find_map(|l| Self::loc_tuple(&l.uri, l.range.start)),
            Link(lls) => lls
                .into_iter()
                .find_map(|l| Self::loc_tuple(&l.target_uri, l.target_range.start)),
        }
    }

    pub(super) fn parse_references(self) -> Vec<(PathBuf, u32, u32)> {
        let Some(result) = self.0.get("result") else {
            return Vec::new();
        };
        serde_json::from_value::<Vec<lsp_types::Location>>(result.clone())
            .map(|ls| {
                ls.into_iter()
                    .filter_map(|l| Self::loc_tuple(&l.uri, l.range.start))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn parse_completion(self) -> Vec<CompletionItem> {
        let Some(result) = self.0.get("result").filter(|v| !v.is_null()) else {
            return Vec::new();
        };
        let items = match serde_json::from_value::<lsp_types::CompletionResponse>(result.clone()) {
            Ok(lsp_types::CompletionResponse::Array(a)) => a,
            Ok(lsp_types::CompletionResponse::List(l)) => l.items,
            Err(_) => return Vec::new(),
        };
        items
            .into_iter()
            .take(200)
            .map(|it| {
                let insert_text = it.insert_text.clone().unwrap_or_else(|| it.label.clone());
                CompletionItem {
                    label: it.label.clone(),
                    insert_text,
                    detail: it.detail.clone().unwrap_or_default(),
                    kind: it.kind.map(|k| format!("{k:?}")).unwrap_or_default(),
                }
            })
            .collect()
    }

    pub(super) fn ref_display(path: &Path, line: u32) -> String {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        format!("{}:{}", name, line + 1)
    }
}

fn respond<E>(mut response: On<Response<E>>, manager: LspManager, mut commands: Commands)
where
    E: Event,
    for<'a> E::Trigger<'a>: Default,
{
    if !manager.origin_current(&response.origin) {
        return;
    }
    if let Some(event) = response.event_mut().event.take() {
        commands.trigger(event);
    }
}

fn request_code_actions(
    mut reader: PopulatedMessageReader<LspCodeActionRequest>,
    manager: LspManager,
    mut commands: Commands,
) {
    for request in reader.read() {
        let diagnostics = manager
            .lookup
            .diagnostics(request.entity)
            .map(|diagnostics| diagnostics.0.as_slice())
            .unwrap_or_default();
        let request = manager.code_actions(
            request.entity,
            &request.path,
            request.from_line,
            request.to_line,
            diagnostics,
        );
        if let Some(request) = request {
            commands.spawn(request.bundle());
        }
    }
}

fn cancel_requests(
    manager: LspManager,
    requests: Populated<(Entity, &LspRequestOperation, &OperationState)>,
    mut commands: Commands,
) {
    for (entity, request, state) in &requests {
        if manager.stamp_current(request.target, &request.stamp) {
            continue;
        }
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).insert(OperationState::Canceled);
        }
        commands.entity(entity).remove::<LspRequestOperation>();
    }
}

fn drain_requests(
    manager: LspManager,
    mut requests: Populated<(
        Entity,
        &LspRequestOperation,
        &OperationState,
        Option<&mut vmux_lsp::Response>,
    )>,
    schemes: Query<&HighlightScheme>,
    browsers: NonSend<Browsers>,
    mut writers: LspResponseWriters,
    mut commands: Commands,
) {
    let dark = schemes.iter().next().is_none_or(|scheme| scheme.dark);
    for (request_entity, request, state, response) in &mut requests {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        commands
            .entity(request_entity)
            .remove::<LspRequestOperation>();
        let Some(mut response) = response else {
            continue;
        };
        if *state != OperationState::Succeeded {
            continue;
        }
        let value = response.0.take();
        commands
            .entity(request_entity)
            .remove::<vmux_lsp::Response>();
        let ready = browsers.can_emit_to(&request.target);
        let origin = LspOrigin {
            owner: request.target,
            stamp: request.stamp,
            operation: match request.kind {
                ReqKind::Rename { .. } | ReqKind::CodeAction => Some(request_entity),
                _ => None,
            },
        };
        writers.dispatch_response(request, value, origin, ready, dark, &manager, &mut commands);
    }
}

fn apply_semantic_tokens(
    mut reader: PopulatedMessageReader<LspSemantic>,
    mut view_params: ParamSet<(LspManager, Query<(Edit, &FileView)>)>,
    mut commands: Commands,
) {
    for message in reader.read() {
        if message
            .origin
            .is_some_and(|origin| !view_params.p0().origin_current(&origin))
        {
            continue;
        }
        let mut views = view_params.p1();
        let Ok((mut edit, view)) = views.get_mut(message.entity) else {
            continue;
        };
        if PathIdentity::resolve(&view.path) != PathIdentity::resolve(&message.path) {
            continue;
        }
        edit.hl.semantic = crate::lsp::semantic::SemanticHighlight::from(message.tokens.clone());
        commands.trigger(ViewportRenderRequest::new(message.entity));
    }
}
