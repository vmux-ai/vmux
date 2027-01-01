use std::path::PathBuf;

use super::editing::document::ReplaceTextRequest;
use crate::edit::buffer::{LspEditedText, TextBuffer};
use crate::host::editor::EditReadOnly;
use crate::host::feedback::EditFailure;
use crate::host::fold_preferences::FileId;
use crate::host::language::LspChangeElapsed;
use crate::host::parked_edits::Parked;
use crate::lsp::manager::{
    BuffersCurrent, DocumentEntry, DocumentVersionAt, LspOrigin, LspRequestedEdit, OriginCurrent,
    SnapshotEntry, WorkspaceView,
};
use crate::lsp::server_request::{AwaitingApplyEdit, ServerReply, ServerRequestSet};
use crate::lsp::workspace_edit::{PlannedDocument, WorkspaceEditPlan};
use crate::platform::BoundedUtf8File;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_ecs::Dirty;
use vmux_ecs::watch::SuppressWatchPath;
use vmux_lsp::{Lookup, lsp_types};
use vmux_path::{AtomicPublication, PathIdentity, ScopedPath};

pub(super) struct WorkspaceEditPlugin;

impl Plugin for WorkspaceEditPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<LspRequestedEdit>()
            .add_systems(Update, apply_lsp.in_set(ServerRequestSet::Answer))
            .add_observer(apply);
    }
}

fn apply_lsp(
    requests: Query<(Entity, &AwaitingApplyEdit)>,
    mut renames: MessageReader<LspRequestedEdit>,
    mut commands: Commands,
) {
    for (request, awaiting) in &requests {
        commands.queue(ApplyWorkspaceEdit::from((request, awaiting)));
    }
    for rename in renames.read() {
        commands.queue(ApplyWorkspaceEdit::from(rename));
    }
}

#[derive(Event)]
struct ApplyWorkspaceEdit {
    request: Option<Entity>,
    target: Option<Entity>,
    server: Option<Entity>,
    transport: Option<uuid::Uuid>,
    origin: Option<LspOrigin>,
    root: PathBuf,
    result: Result<lsp_types::WorkspaceEdit, String>,
}

impl From<(Entity, &AwaitingApplyEdit)> for ApplyWorkspaceEdit {
    fn from((request, awaiting): (Entity, &AwaitingApplyEdit)) -> Self {
        Self {
            request: Some(request),
            target: None,
            server: awaiting.server,
            transport: awaiting.transport,
            origin: None,
            root: awaiting.root.clone(),
            result: Ok(awaiting.params.edit.clone()),
        }
    }
}

impl From<&LspRequestedEdit> for ApplyWorkspaceEdit {
    fn from(rename: &LspRequestedEdit) -> Self {
        Self {
            request: None,
            target: Some(rename.entity),
            server: rename.origin.map(|origin| origin.stamp.core.server),
            transport: None,
            origin: rename.origin,
            root: rename.root.clone(),
            result: rename.result.clone(),
        }
    }
}

impl Command for ApplyWorkspaceEdit {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.trigger(self);
    }
}

#[derive(QueryData)]
struct ParkedWorkspaceView {
    entity: Entity,
    file_id: &'static FileId,
    editor: EditReadOnly,
    unsent: Has<Dirty<LspChangeElapsed>>,
}

fn apply(
    request: On<ApplyWorkspaceEdit>,
    views: Query<WorkspaceView>,
    parked: Query<ParkedWorkspaceView, With<Parked>>,
    documents: Query<DocumentEntry>,
    snapshots: Query<SnapshotEntry>,
    lookup: Lookup,
    mut replies: MessageWriter<ServerReply>,
    mut commands: Commands,
) {
    let origin_stale = request.origin.is_some_and(|origin| {
        !views.get(origin.owner).is_ok_and(|row| {
            OriginCurrent::from((
                &origin,
                row.view.path.as_path(),
                row.editor.core.revision.content,
                &lookup,
            ))
            .0
        })
    });
    let transport_stale = request.origin.is_none()
        && request.server.is_some_and(|server| {
            !request
                .transport
                .is_some_and(|identity| lookup.transport_current(server, identity))
        });
    let refusal = if origin_stale {
        Some("document changed since the edit was computed".to_string())
    } else if transport_stale {
        Some("language server instance is no longer current".to_string())
    } else {
        match PreparedWorkspaceEdit::try_from((
            &*request, &views, &parked, &documents, &snapshots, &lookup,
        )) {
            Ok(prepared) => {
                let mut error = None;
                for document in prepared.0 {
                    if document.targets.is_empty() {
                        if let Err(err) = AtomicPublication::from((
                            document.path.as_path(),
                            document.updated.as_bytes(),
                        ))
                        .result
                        {
                            error = Some(format!("{}: {err}", document.path.as_path().display()));
                            break;
                        }
                        commands.trigger(SuppressWatchPath::from(document.path.as_path()));
                        for row in &parked {
                            if PathIdentity::from(&row.file_id.0) == document.identity {
                                commands.entity(row.entity).try_despawn();
                            }
                        }
                        continue;
                    }
                    for entity in document.targets {
                        let Ok(row) = views.get(entity) else {
                            error = Some(format!(
                                "{} is no longer open",
                                document.path.as_path().display()
                            ));
                            break;
                        };
                        commands.trigger(ReplaceTextRequest {
                            entity,
                            document: Some(row.editor.core.revision.identity),
                            text: document.updated.clone(),
                        });
                    }
                    if error.is_some() {
                        break;
                    }
                }
                error
            }
            Err(reason) => Some(reason),
        }
    };
    if let Some(request) = request.request {
        replies.write(ServerReply {
            request,
            result: match &refusal {
                None => serde_json::json!({ "applied": true }),
                Some(reason) => {
                    serde_json::json!({ "applied": false, "failureReason": reason })
                }
            },
        });
    } else if let (Some(target), Some(reason)) = (request.target, refusal) {
        commands.trigger(EditFailure { target, reason });
    }
}

struct PreparedWorkspaceEdit(Vec<PreparedDocument>);

impl<'a>
    TryFrom<(
        &'a ApplyWorkspaceEdit,
        &'a Query<'_, '_, WorkspaceView>,
        &'a Query<'_, '_, ParkedWorkspaceView, With<Parked>>,
        &'a Query<'_, '_, DocumentEntry>,
        &'a Query<'_, '_, SnapshotEntry>,
        &'a Lookup<'_, '_>,
    )> for PreparedWorkspaceEdit
{
    type Error = String;

    fn try_from(
        (request, views, parked, documents, snapshots, lookup): (
            &'a ApplyWorkspaceEdit,
            &'a Query<'_, '_, WorkspaceView>,
            &'a Query<'_, '_, ParkedWorkspaceView, With<Parked>>,
            &'a Query<'_, '_, DocumentEntry>,
            &'a Query<'_, '_, SnapshotEntry>,
            &'a Lookup<'_, '_>,
        ),
    ) -> Result<Self, String> {
        let edit = request.result.as_ref().map_err(Clone::clone)?;
        let plan = WorkspaceEditPlan::try_from((request.root.as_path(), edit))
            .map_err(|e| e.to_string())?;
        let mut prepared: Vec<PreparedDocument> = Vec::with_capacity(plan.documents.len());
        for document in plan.documents {
            let wanted = PathIdentity::from(document.path.as_path());
            if let Some(existing) = prepared.iter_mut().find(|entry| entry.identity == wanted) {
                existing.updated = FoldedDocument::try_from((
                    &*existing,
                    document,
                    request.server,
                    request.origin.as_ref(),
                    views,
                    documents,
                    snapshots,
                    lookup,
                ))?
                .0;
                continue;
            }
            prepared.push(PreparedDocument::try_from((
                document,
                wanted,
                request.server,
                request.origin.as_ref(),
                views,
                parked,
                documents,
                snapshots,
                lookup,
            ))?);
        }
        Ok(Self(prepared))
    }
}

struct FoldedDocument(String);

impl<'a>
    TryFrom<(
        &'a PreparedDocument,
        PlannedDocument,
        Option<Entity>,
        Option<&'a LspOrigin>,
        &'a Query<'_, '_, WorkspaceView>,
        &'a Query<'_, '_, DocumentEntry>,
        &'a Query<'_, '_, SnapshotEntry>,
        &'a Lookup<'_, '_>,
    )> for FoldedDocument
{
    type Error = String;

    fn try_from(
        (existing, document, server, origin, views, documents, snapshots, lookup): (
            &'a PreparedDocument,
            PlannedDocument,
            Option<Entity>,
            Option<&'a LspOrigin>,
            &'a Query<'_, '_, WorkspaceView>,
            &'a Query<'_, '_, DocumentEntry>,
            &'a Query<'_, '_, SnapshotEntry>,
            &'a Lookup<'_, '_>,
        ),
    ) -> Result<Self, String> {
        let path = document.path.as_path();
        if document.version.is_some_and(|expected| {
            DocumentVersionAt::from((server, path, lookup, documents)).0 != Some(expected)
        }) {
            return Err(format!(
                "{} changed since the edit was computed",
                path.display()
            ));
        }
        if document.version.is_none()
            && origin.is_some_and(|origin| {
                !BuffersCurrent::from((origin, path, existing.targets.as_slice(), snapshots, views))
                    .0
            })
        {
            return Err(format!(
                "{} changed since the edit was accepted",
                path.display()
            ));
        }
        let buffer =
            TextBuffer::from((path.to_path_buf(), String::new(), existing.updated.as_str()));
        let updated = LspEditedText::try_from((&buffer, document.edits.as_slice()))
            .map_err(|error| format!("{}: {error}", path.display()))?
            .0;
        Ok(Self(updated))
    }
}

struct PreparedDocument {
    identity: PathIdentity,
    path: ScopedPath,
    targets: Vec<Entity>,
    updated: String,
}

impl<'a>
    TryFrom<(
        PlannedDocument,
        PathIdentity,
        Option<Entity>,
        Option<&'a LspOrigin>,
        &'a Query<'_, '_, WorkspaceView>,
        &'a Query<'_, '_, ParkedWorkspaceView, With<Parked>>,
        &'a Query<'_, '_, DocumentEntry>,
        &'a Query<'_, '_, SnapshotEntry>,
        &'a Lookup<'_, '_>,
    )> for PreparedDocument
{
    type Error = String;

    fn try_from(
        (document, wanted, server, origin, views, parked, documents, snapshots, lookup): (
            PlannedDocument,
            PathIdentity,
            Option<Entity>,
            Option<&'a LspOrigin>,
            &'a Query<'_, '_, WorkspaceView>,
            &'a Query<'_, '_, ParkedWorkspaceView, With<Parked>>,
            &'a Query<'_, '_, DocumentEntry>,
            &'a Query<'_, '_, SnapshotEntry>,
            &'a Lookup<'_, '_>,
        ),
    ) -> Result<Self, String> {
        let path = document.path.as_path();
        let display = path.display();
        if document.version.is_some_and(|expected| {
            DocumentVersionAt::from((server, path, lookup, documents)).0 != Some(expected)
        }) {
            return Err(format!("{display} changed since the edit was computed"));
        }
        let targets: Vec<Entity> = views
            .iter()
            .filter_map(|row| (PathIdentity::from(&row.view.path) == wanted).then_some(row.entity))
            .collect();
        if document.version.is_none()
            && origin.is_some_and(|origin| {
                !BuffersCurrent::from((origin, path, targets.as_slice(), snapshots, views)).0
            })
        {
            return Err(format!("{display} changed since the edit was accepted"));
        }
        if targets
            .iter()
            .any(|entity| views.get(*entity).is_ok_and(|row| row.unsent))
        {
            return Err(format!(
                "{display} has changes not yet sent to the language server"
            ));
        }
        if targets.is_empty()
            && parked.iter().any(|row| {
                PathIdentity::from(&row.file_id.0) == wanted
                    && (row.editor.core.revision.dirty || row.unsent)
            })
        {
            return Err(format!("{display} has unsaved changes in a parked tab"));
        }
        let source = if targets.is_empty() {
            BoundedUtf8File::try_from((path, 16 * 1024 * 1024))
                .map(|file| file.0)
                .map_err(|_| format!("{display} could not be read"))?
        } else {
            let mut texts = targets
                .iter()
                .filter_map(|entity| views.get(*entity).ok())
                .map(|row| row.editor.core.buffer.rope.to_string());
            let first = texts.next().unwrap_or_default();
            if texts.any(|text| text != first) {
                return Err(format!(
                    "{display} is open more than once with different contents"
                ));
            }
            first
        };
        let buffer = TextBuffer::from((path.to_path_buf(), String::new(), source.as_str()));
        let updated = LspEditedText::try_from((&buffer, document.edits.as_slice()))
            .map_err(|error| format!("{display}: {error}"))?
            .0;
        Ok(Self {
            identity: wanted,
            path: document.path,
            targets,
            updated,
        })
    }
}

#[cfg(test)]
mod tests;
