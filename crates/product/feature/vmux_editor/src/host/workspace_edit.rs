use std::io::Read;

use crate::host::editor::EditReadOnly;
use bevy::prelude::*;
use bevy::prelude::{App, Commands, Entity, MessageReader, On, Plugin, Query, With};

use super::editor::FileView;
use super::file_lifecycle::SelfWrites;
use crate::lsp::workspace_edit::WorkspaceEditPlan;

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

#[derive(bevy::ecs::system::SystemParam)]
struct WorkspaceEdits<'w, 's> {
    views: Query<'w, 's, (Entity, &'static FileView, EditReadOnly)>,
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
        existing.updated = buffer
            .with_lsp_edits(&document.edits)
            .map_err(|error| format!("{}: {error}", document.path.as_path().display()))?;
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
        if document.version.is_some_and(|expected| {
            self.manager
                .document_version_from(server, document.path.as_path())
                != Some(expected)
        }) {
            return Err(format!(
                "{} changed since the edit was computed",
                document.path.as_path().display()
            ));
        }

        let targets: Vec<Entity> = self
            .views
            .iter()
            .filter(|(_, view, ..)| vmux_path::PathIdentity::resolve(&view.path) == wanted)
            .map(|(entity, ..)| entity)
            .collect();
        if document.version.is_none()
            && origin.is_some_and(|origin| {
                !self
                    .manager
                    .buffers_current(origin, document.path.as_path(), &targets)
            })
        {
            return Err(format!(
                "{} changed since the edit was accepted",
                document.path.as_path().display()
            ));
        }
        if targets.iter().any(|entity| self.unsent.contains(*entity)) {
            return Err(format!(
                "{} has changes not yet sent to the language server",
                document.path.as_path().display()
            ));
        }
        let source = if targets.is_empty() {
            const MAX_WORKSPACE_EDIT_BYTES: u64 = 16 * 1024 * 1024;
            let path = document.path.as_path();
            let meta = crate::driver::fs::EditorFsIo::metadata(path)
                .map_err(|_| format!("{} could not be read", path.display()))?;
            if !meta.file_type().is_file() || meta.len() > MAX_WORKSPACE_EDIT_BYTES {
                return Err(format!("{} could not be read", path.display()));
            }
            let file = crate::driver::fs::EditorFsIo::open(path)
                .map_err(|_| format!("{} could not be read", path.display()))?;
            if !file.metadata().is_ok_and(|opened| {
                opened.file_type().is_file() && opened.len() <= MAX_WORKSPACE_EDIT_BYTES
            }) {
                return Err(format!("{} could not be read", path.display()));
            }
            let mut bytes = Vec::with_capacity(meta.len() as usize);
            file.take(MAX_WORKSPACE_EDIT_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| format!("{} could not be read", path.display()))?;
            if bytes.len() as u64 > MAX_WORKSPACE_EDIT_BYTES {
                return Err(format!("{} could not be read", path.display()));
            }
            String::from_utf8(bytes).map_err(|_| format!("{} could not be read", path.display()))?
        } else {
            let mut texts = targets
                .iter()
                .filter_map(|entity| self.views.get(*entity).ok())
                .map(|(_, _, editor)| editor.core.buffer.text());
            let first = texts.next().unwrap_or_default();
            if texts.any(|text| text != first) {
                return Err(format!(
                    "{} is open more than once with different contents",
                    document.path.as_path().display()
                ));
            }
            first
        };
        let buffer = crate::edit::buffer::TextBuffer::from_text(
            document.path.as_path().to_path_buf(),
            String::new(),
            &source,
        );
        let updated = buffer
            .with_lsp_edits(&document.edits)
            .map_err(|error| format!("{}: {error}", document.path.as_path().display()))?;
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
                vmux_path::PathIdentity::resolve(document.path.as_path()).into_path_buf(),
                std::time::Instant::now(),
            );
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
