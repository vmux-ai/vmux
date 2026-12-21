use crate::host::editor::EditReadOnly;
use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Commands, Entity, MessageReader, On, Query, With};

use super::edit::buffer::LspEditedText;
use super::editor::FileView;
use super::file_lifecycle::SelfWrites;
use crate::lsp::workspace_edit::WorkspaceEditPlan;
use crate::platform::{EditorPlatform, Host};

pub(super) struct WorkspaceEditPlugin;

impl Plugin for WorkspaceEditPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<crate::lsp::manager::LspRequestedEdit>()
            .add_systems(
                Update,
                apply_lsp.in_set(crate::lsp::server_request::ServerRequestSet::Answer),
            )
            .add_observer(apply);
    }
}

fn apply_lsp(
    requests: Query<(Entity, &crate::lsp::server_request::AwaitingApplyEdit)>,
    mut renames: MessageReader<crate::lsp::manager::LspRequestedEdit>,
    mut commands: Commands,
) {
    for (request, awaiting) in &requests {
        commands.queue(ApplyWorkspaceEdit::from_server(request, awaiting));
    }
    for rename in renames.read() {
        commands.queue(ApplyWorkspaceEdit::from_rename(rename));
    }
}

#[derive(Event)]
struct ApplyWorkspaceEdit {
    request: Option<Entity>,
    target: Option<Entity>,
    server: Option<Entity>,
    transport: Option<uuid::Uuid>,
    origin: Option<crate::lsp::manager::LspOrigin>,
    root: std::path::PathBuf,
    result: Result<lsp_types::WorkspaceEdit, String>,
}

impl ApplyWorkspaceEdit {
    fn from_server(
        request: Entity,
        awaiting: &crate::lsp::server_request::AwaitingApplyEdit,
    ) -> Self {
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

    fn from_rename(rename: &crate::lsp::manager::LspRequestedEdit) -> Self {
        Self {
            request: None,
            target: Some(rename.entity),
            server: rename.origin.map(|origin| origin.server()),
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

fn apply(request: On<ApplyWorkspaceEdit>, mut edits: WorkspaceEdits) {
    let refusal = if request
        .origin
        .is_some_and(|origin| !edits.manager.origin_current(&origin))
    {
        Some("document changed since the edit was computed".to_string())
    } else if request
        .server
        .is_some_and(|server| !edits.manager.transport_current(server, request.transport))
        && request.origin.is_none()
    {
        Some("language server instance is no longer current".to_string())
    } else {
        DocumentApplier(&mut edits).apply(&request)
    };
    if let Some(request) = request.request {
        edits
            .replies
            .write(crate::lsp::server_request::ServerReply {
                request,
                result: match &refusal {
                    None => serde_json::json!({ "applied": true }),
                    Some(reason) => {
                        serde_json::json!({ "applied": false, "failureReason": reason })
                    }
                },
            });
    } else if let (Some(target), Some(reason)) = (request.target, refusal) {
        edits
            .commands
            .trigger(super::feedback::EditFailure::new(target, reason));
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct WorkspaceEdits<'w, 's> {
    views: Query<'w, 's, (Entity, &'static FileView, EditReadOnly)>,
    parked: Query<
        'w,
        's,
        (
            Entity,
            &'static super::fold_preferences::FileId,
            EditReadOnly,
        ),
        With<super::parked_edits::Parked>,
    >,
    self_writes: NonSendMut<'w, SelfWrites>,
    manager: crate::lsp::manager::LspManager<'w, 's>,
    unsent: Query<'w, 's, (), With<super::language::LspEditDirty>>,
    replies: MessageWriter<'w, crate::lsp::server_request::ServerReply>,
    commands: Commands<'w, 's>,
}

struct DocumentApplier<'a, 'w, 's>(&'a mut WorkspaceEdits<'w, 's>);

impl DocumentApplier<'_, '_, '_> {
    fn apply(&mut self, request: &ApplyWorkspaceEdit) -> Option<String> {
        let edit = match &request.result {
            Ok(edit) => edit,
            Err(reason) => return Some(reason.clone()),
        };
        let plan = match WorkspaceEditPlan::within(&request.root, edit) {
            Ok(plan) => plan,
            Err(error) => return Some(error.to_string()),
        };
        let mut prepared: Vec<PreparedDocument> = Vec::with_capacity(plan.documents.len());
        for document in plan.documents {
            let wanted = vmux_path::PathIdentity::resolve(document.path.as_path());
            if let Some(existing) = prepared.iter_mut().find(|entry| entry.identity == wanted) {
                if let Err(reason) =
                    self.fold(existing, document, request.server, request.origin.as_ref())
                {
                    return Some(reason);
                }
                continue;
            }
            match self
                .0
                .prepare_document(document, wanted, request.server, request.origin.as_ref())
            {
                Ok(document) => prepared.push(document),
                Err(reason) => return Some(reason),
            }
        }
        for document in prepared {
            if let Err(reason) = self.0.apply_document(document) {
                return Some(reason);
            }
        }
        None
    }

    fn fold(
        &self,
        existing: &mut PreparedDocument,
        document: crate::lsp::workspace_edit::PlannedDocument,
        server: Option<Entity>,
        origin: Option<&crate::lsp::manager::LspOrigin>,
    ) -> Result<(), String> {
        if document.version.is_some_and(|expected| {
            self.0
                .manager
                .document_version_from(server, document.path.as_path())
                != Some(expected)
        }) {
            return Err(format!(
                "{} changed since the edit was computed",
                document.path.as_path().display()
            ));
        }
        if document.version.is_none()
            && origin.is_some_and(|origin| {
                !self
                    .0
                    .manager
                    .buffers_current(origin, document.path.as_path(), &existing.targets)
            })
        {
            return Err(format!(
                "{} changed since the edit was accepted",
                document.path.as_path().display()
            ));
        }
        let buffer = crate::edit::buffer::TextBuffer::from_text(
            document.path.as_path().to_path_buf(),
            String::new(),
            &existing.updated,
        );
        existing.updated = LspEditedText::try_from((&buffer, document.edits.as_slice()))
            .map_err(|error| format!("{}: {error}", document.path.as_path().display()))?
            .0;
        Ok(())
    }
}

impl WorkspaceEdits<'_, '_> {
    fn prepare_document(
        &self,
        document: crate::lsp::workspace_edit::PlannedDocument,
        wanted: vmux_path::PathIdentity,
        server: Option<Entity>,
        origin: Option<&crate::lsp::manager::LspOrigin>,
    ) -> Result<PreparedDocument, String> {
        let path = document.path.as_path();
        let display = path.display();
        if document.version.is_some_and(|expected| {
            self.manager.document_version_from(server, path) != Some(expected)
        }) {
            return Err(format!("{display} changed since the edit was computed"));
        }
        let targets: Vec<Entity> = self
            .views
            .iter()
            .filter_map(|(entity, view, ..)| {
                (vmux_path::PathIdentity::resolve(&view.path) == wanted).then_some(entity)
            })
            .collect();
        if document.version.is_none()
            && origin.is_some_and(|origin| !self.manager.buffers_current(origin, path, &targets))
        {
            return Err(format!("{display} changed since the edit was accepted"));
        }
        if targets.iter().any(|entity| self.unsent.contains(*entity)) {
            return Err(format!(
                "{display} has changes not yet sent to the language server"
            ));
        }
        if targets.is_empty()
            && self.parked.iter().any(|(entity, file_id, editor)| {
                vmux_path::PathIdentity::resolve(&file_id.0) == wanted
                    && (editor.core.revision.dirty || self.unsent.contains(entity))
            })
        {
            return Err(format!("{display} has unsaved changes in a parked tab"));
        }
        let source = if targets.is_empty() {
            Host::read_bounded_utf8(path, 16 * 1024 * 1024)
                .map_err(|_| format!("{display} could not be read"))?
        } else {
            let mut texts = targets
                .iter()
                .filter_map(|entity| self.views.get(*entity).ok())
                .map(|(_, _, editor)| {
                    crate::host::edit::buffer::TextBufferOps(editor.core.buffer).text()
                });
            let first = texts.next().unwrap_or_default();
            if texts.any(|text| text != first) {
                return Err(format!(
                    "{display} is open more than once with different contents"
                ));
            }
            first
        };
        let buffer =
            crate::edit::buffer::TextBuffer::from_text(path.to_path_buf(), String::new(), &source);
        let updated = LspEditedText::try_from((&buffer, document.edits.as_slice()))
            .map_err(|error| format!("{display}: {error}"))?
            .0;
        Ok(PreparedDocument {
            identity: wanted,
            path: document.path,
            targets,
            updated,
        })
    }

    fn apply_document(&mut self, document: PreparedDocument) -> Result<(), String> {
        if document.targets.is_empty() {
            vmux_path::AtomicFile::write(document.path.as_path(), document.updated.as_bytes())
                .map_err(|error| format!("{}: {error}", document.path.as_path().display()))?;
            self.self_writes.0.insert(
                std::path::PathBuf::from(vmux_path::PathIdentity::resolve(document.path.as_path())),
                std::time::Instant::now(),
            );
            for (entity, file_id, _) in &self.parked {
                if vmux_path::PathIdentity::resolve(&file_id.0) == document.identity {
                    self.commands.entity(entity).try_despawn();
                }
            }
            return Ok(());
        }
        for entity in document.targets {
            let Ok((_, _, editor)) = self.views.get(entity) else {
                return Err(format!(
                    "{} is no longer open",
                    document.path.as_path().display()
                ));
            };
            self.commands
                .trigger(super::editing::document::ReplaceTextRequest {
                    entity,
                    document: Some(editor.core.revision.identity),
                    text: document.updated.clone(),
                });
        }
        Ok(())
    }
}

struct PreparedDocument {
    identity: vmux_path::PathIdentity,
    path: vmux_path::ScopedPath,
    targets: Vec<Entity>,
    updated: String,
}

#[cfg(test)]
mod tests;
