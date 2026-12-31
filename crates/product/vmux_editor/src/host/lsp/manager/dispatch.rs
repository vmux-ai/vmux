use crate::host::editing::document::{CompletionInsertRequest, InsertTextRequest};
use crate::lsp::semantic::{DeltaTokens, SemanticHighlight, SemanticLegend, SemanticToken};
use crate::lsp::uri::FileUri as LspFileUri;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::CompletionItem;
use vmux_ecs::OperationState;
use vmux_lsp::Lookup;
use vmux_lsp::lsp_types;
use vmux_lsp::lsp_types::GotoDefinitionResponse::*;
use vmux_lsp::lsp_types::{
    DocumentChanges, OneOf, OptionalVersionedTextDocumentIdentifier, TextDocumentEdit,
};
use vmux_lsp::uri::FilePath as LspFilePath;
use vmux_path::PathIdentity;

use super::lines::LspFoldsParser;
use super::{
    BuiltLspRequest, CapturedBuffers, DiagnosticsSet, DocumentSet, LspCodeActionRequest, LspFolds,
    LspGoto, LspLine, LspOrigin, LspRequestInput, LspRequestOperation, LspRequestedEdit,
    LspSemantic, OpenDocParent, OriginCurrent, ReqKind, Response, SnapshotView, StampCurrent,
};
use crate::host::editor::{Edit, EditReadOnly, FileView};
use crate::host::feedback::EditFailure;
use crate::host::panel::{CompletionResult, ReferencesResult};
use crate::host::viewport::ViewportRenderRequest;

pub(super) struct RequestsPlugin;

impl Plugin for RequestsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(respond::<FileUiStateWrite>)
            .add_observer(respond::<EditFailure>)
            .add_observer(respond::<ReferencesResult>)
            .add_observer(respond::<CompletionResult>)
            .add_observer(respond::<CompletionInsertRequest>)
            .add_observer(respond::<InsertTextRequest>)
            .add_observer(publish_message_response)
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
                (drain_requests, ApplyDeferred, apply_semantic_tokens)
                    .chain()
                    .after(vmux_lsp::Set::Requests),
            );
    }
}

#[derive(Event)]
pub(super) struct LspResponseReady {
    pub(super) target: Entity,
    pub(super) kind: ReqKind,
    pub(super) value: serde_json::Value,
    pub(super) origin: LspOrigin,
}

pub(super) struct LspResponseDecoder<'a>(pub(super) &'a serde_json::Value);

struct DecodedLocation(Option<(PathBuf, u32, u32)>);

impl From<(&lsp_types::Uri, lsp_types::Position)> for DecodedLocation {
    fn from((uri, pos): (&lsp_types::Uri, lsp_types::Position)) -> Self {
        let Ok(LspFilePath(path)) = LspFilePath::try_from(uri.as_str()) else {
            return Self(None);
        };
        Self(Some((path, pos.line, pos.character)))
    }
}

struct DecodedSemanticTokens(Vec<SemanticToken>);

impl From<(&serde_json::Value, Option<&SemanticLegend>)> for DecodedSemanticTokens {
    fn from((value, legend): (&serde_json::Value, Option<&SemanticLegend>)) -> Self {
        let (Some(legend), Some(data)) = (
            legend,
            value.pointer("/result/data").and_then(|d| d.as_array()),
        ) else {
            return Self(Vec::new());
        };
        let data: Vec<u32> = data
            .iter()
            .filter_map(|n| n.as_u64().and_then(|n| u32::try_from(n).ok()))
            .collect();
        Self(Vec::from(DeltaTokens {
            legend,
            data: &data,
        }))
    }
}

struct SingleDocumentEdit(Option<lsp_types::WorkspaceEdit>);

impl From<(&Path, Vec<lsp_types::TextEdit>)> for SingleDocumentEdit {
    fn from((path, edits): (&Path, Vec<lsp_types::TextEdit>)) -> Self {
        let Ok(file_uri) = LspFileUri::try_from(path) else {
            return Self(None);
        };
        let Ok(uri) = file_uri.0.parse::<lsp_types::Uri>() else {
            return Self(None);
        };
        let text_document = OptionalVersionedTextDocumentIdentifier { uri, version: None };
        let edits = edits.into_iter().map(OneOf::Left).collect();
        let edits = vec![TextDocumentEdit {
            text_document,
            edits,
        }];
        Self(Some(lsp_types::WorkspaceEdit {
            document_changes: Some(DocumentChanges::Edits(edits)),
            ..Default::default()
        }))
    }
}

impl From<LspResponseDecoder<'_>> for Option<(PathBuf, u32, u32)> {
    fn from(decoder: LspResponseDecoder<'_>) -> Self {
        let result = decoder.0.get("result").filter(|v| !v.is_null())?;
        match serde_json::from_value::<lsp_types::GotoDefinitionResponse>(result.clone()).ok()? {
            Scalar(l) => DecodedLocation::from((&l.uri, l.range.start)).0,
            Array(ls) => ls
                .into_iter()
                .find_map(|l| DecodedLocation::from((&l.uri, l.range.start)).0),
            Link(lls) => lls
                .into_iter()
                .find_map(|l| DecodedLocation::from((&l.target_uri, l.target_range.start)).0),
        }
    }
}

impl From<LspResponseDecoder<'_>> for Vec<(PathBuf, u32, u32)> {
    fn from(decoder: LspResponseDecoder<'_>) -> Self {
        let Some(result) = decoder.0.get("result") else {
            return Vec::new();
        };
        serde_json::from_value::<Vec<lsp_types::Location>>(result.clone())
            .map(|ls| {
                ls.into_iter()
                    .filter_map(|l| DecodedLocation::from((&l.uri, l.range.start)).0)
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl From<LspResponseDecoder<'_>> for Vec<CompletionItem> {
    fn from(decoder: LspResponseDecoder<'_>) -> Self {
        let Some(result) = decoder.0.get("result").filter(|v| !v.is_null()) else {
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
}

fn respond<E>(
    mut response: On<Response<E>>,
    views: Query<(&FileView, EditReadOnly)>,
    lookup: Lookup,
    mut commands: Commands,
) where
    E: Event,
    for<'a> E::Trigger<'a>: Default,
{
    let origin = response.origin;
    let Ok((view, editor)) = views.get(origin.owner) else {
        return;
    };
    if !OriginCurrent::from((
        &origin,
        view.path.as_path(),
        editor.core.revision.content,
        &lookup,
    ))
    .0
    {
        return;
    }
    if let Some(event) = response.event_mut().event.take() {
        commands.trigger(event);
    }
}

fn request_code_actions(
    mut reader: PopulatedMessageReader<LspCodeActionRequest>,
    views: Query<SnapshotView>,
    documents: Query<OpenDocParent>,
    lookup: Lookup,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Ok(row) = views.get(request.entity) else {
            continue;
        };
        let Some(core) = lookup.document(request.entity, &request.path) else {
            continue;
        };
        let diagnostics = lookup
            .diagnostics(request.entity)
            .map(|diagnostics| diagnostics.0.as_slice())
            .unwrap_or_default();
        let overlapping: Vec<&lsp_types::Diagnostic> = diagnostics
            .iter()
            .filter(|d| {
                d.range.start.line <= request.to_line && d.range.end.line >= request.from_line
            })
            .collect();
        let end_col = LspLine::from((&row.editor.core.buffer.rope, request.to_line))
            .as_ref()
            .encode_utf16()
            .count() as u32;
        let buffers = CapturedBuffers::from((core.server, &views, &documents)).0;
        if let Some(pending) = BuiltLspRequest::from(LspRequestInput {
            entity: request.entity,
            path: &request.path,
            content_version: row.editor.core.revision.content,
            synced: row.synced,
            unsent: row.unsent,
            lookup: &lookup,
            method: "textDocument/codeAction",
            extra: serde_json::json!({
                "range": {
                    "start": { "line": request.from_line, "character": 0 },
                    "end": { "line": request.to_line, "character": end_col },
                },
                "context": { "diagnostics": overlapping },
            }),
            kind: ReqKind::CodeAction,
            buffers: Some(buffers),
        })
        .0
        {
            commands.queue(pending);
        }
    }
}

fn cancel_requests(
    views: Query<(&FileView, EditReadOnly)>,
    lookup: Lookup,
    requests: Populated<(Entity, &LspRequestOperation, &OperationState)>,
    mut commands: Commands,
) {
    for (entity, request, state) in &requests {
        let current = views.get(request.target).is_ok_and(|(view, editor)| {
            StampCurrent::from((
                request.target,
                &request.stamp,
                view.path.as_path(),
                editor.core.revision.content,
                &lookup,
            ))
            .0
        });
        if current {
            continue;
        }
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).insert(OperationState::Canceled);
        }
        commands.entity(entity).remove::<LspRequestOperation>();
    }
}

fn drain_requests(
    mut requests: Populated<(
        Entity,
        &LspRequestOperation,
        &OperationState,
        Option<&mut vmux_lsp::Response>,
    )>,
    mut commands: Commands,
) {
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
        let origin = LspOrigin {
            owner: request.target,
            stamp: request.stamp,
            operation: match request.kind {
                ReqKind::Rename { .. } | ReqKind::CodeAction => Some(request_entity),
                _ => None,
            },
        };
        commands.trigger(LspResponseReady {
            target: request.target,
            kind: request.kind.clone(),
            value,
            origin,
        });
    }
}

fn publish_message_response(
    trigger: On<LspResponseReady>,
    lookup: Lookup,
    mut goto: MessageWriter<LspGoto>,
    mut folds: MessageWriter<LspFolds>,
    mut semantic: MessageWriter<LspSemantic>,
    mut edit: MessageWriter<LspRequestedEdit>,
) {
    let event = trigger.event();
    let origin = event.origin;
    match &event.kind {
        ReqKind::Definition => {
            if let Some((path, line, utf16_col)) = Option::from(LspResponseDecoder(&event.value)) {
                goto.write(LspGoto {
                    entity: event.target,
                    path,
                    line,
                    utf16_col,
                    origin: Some(origin),
                });
            }
        }
        ReqKind::Rename { root } => {
            let payload = event.value.get("result").cloned().unwrap_or_default();
            let result = if payload.is_null() {
                Err("the language server would not rename this".to_string())
            } else {
                serde_json::from_value::<lsp_types::WorkspaceEdit>(payload)
                    .map_err(|e| format!("the rename could not be read: {e}"))
            };
            edit.write(LspRequestedEdit {
                entity: event.target,
                root: root.clone(),
                result,
                origin: Some(origin),
            });
        }
        ReqKind::Formatting { path, root } => {
            if event.value.get("error").is_none()
                && event
                    .value
                    .get("result")
                    .is_some_and(serde_json::Value::is_null)
            {
                return;
            }
            let payload = event.value.get("result").cloned().unwrap_or_default();
            let result = match serde_json::from_value::<Vec<lsp_types::TextEdit>>(payload) {
                Ok(edits) if edits.is_empty() => return,
                Ok(edits) => SingleDocumentEdit::from((path.as_path(), edits))
                    .0
                    .ok_or_else(|| format!("{} has no URI to format", path.display())),
                Err(_) => Err("the language server would not format this".to_string()),
            };
            edit.write(LspRequestedEdit {
                entity: event.target,
                root: root.clone(),
                result,
                origin: Some(origin),
            });
        }
        ReqKind::Folding { path } => {
            let result = event
                .value
                .get("result")
                .unwrap_or(&serde_json::Value::Null);
            folds.write(LspFolds {
                entity: event.target,
                path: path.clone(),
                regions: Vec::from(LspFoldsParser(result)),
                origin: Some(origin),
            });
        }
        ReqKind::SemanticTokens { key, path } => {
            let legend = lookup
                .server(key)
                .and_then(|server| lookup.transport(server))
                .and_then(|client| SemanticLegend::try_from(client.as_ref()).ok());
            semantic.write(LspSemantic {
                entity: event.target,
                path: path.clone(),
                tokens: DecodedSemanticTokens::from((&event.value, legend.as_ref())).0,
                origin: Some(origin),
            });
        }
        _ => {}
    }
}

fn apply_semantic_tokens(
    mut reader: PopulatedMessageReader<LspSemantic>,
    mut views: Query<(Edit, &FileView)>,
    lookup: Lookup,
    mut commands: Commands,
) {
    for message in reader.read() {
        let Ok((mut edit, view)) = views.get_mut(message.entity) else {
            continue;
        };
        if message.origin.is_some_and(|origin| {
            origin.owner != message.entity
                || !OriginCurrent::from((
                    &origin,
                    view.path.as_path(),
                    edit.core.revision.content,
                    &lookup,
                ))
                .0
        }) {
            continue;
        }
        if PathIdentity::resolve(&view.path) != PathIdentity::resolve(&message.path) {
            continue;
        }
        edit.hl.semantic = SemanticHighlight::from(message.tokens.clone());
        commands.trigger(ViewportRenderRequest::from(message.entity));
    }
}
