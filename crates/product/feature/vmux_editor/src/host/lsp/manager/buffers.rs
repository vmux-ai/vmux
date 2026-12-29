use std::collections::BTreeMap;
use std::path::Path;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_contract::event::EditorCapability;
use vmux_ecs::Dirty;
use vmux_lsp::{DocumentBinding, Lookup};
use vmux_path::PathIdentity;

use super::{BufferSnapshot, LspOrigin, LspSynced, RequestStamp};
use crate::EditorSettings;
use crate::host::editor::{EditReadOnly, FileView};
use crate::host::language::LspChangeElapsed;
use crate::lsp::OpenDoc;
use crate::lsp::registry::ServerSpec;

#[derive(Clone, Copy)]
pub(super) struct ServerOverrides<'a>(pub(super) &'a EditorSettings);

impl From<ServerOverrides<'_>> for BTreeMap<String, ServerSpec> {
    fn from(overrides: ServerOverrides<'_>) -> Self {
        overrides
            .0
            .lsp
            .servers
            .iter()
            .map(|(ext, o)| {
                (
                    ext.clone(),
                    ServerSpec {
                        extensions: vec![ext.clone()],
                        command: o.command.clone(),
                        args: o.args.clone(),
                        language_id: o.language_id.clone(),
                        root_markers: o.root_markers.clone(),
                        package: None,
                    },
                )
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct StampCurrent(pub(crate) bool);

impl<'a>
    From<(
        Entity,
        &'a RequestStamp,
        &'a Path,
        uuid::Uuid,
        &'a Lookup<'_, '_>,
    )> for StampCurrent
{
    fn from(
        (owner, stamp, path, content_version, lookup): (
            Entity,
            &'a RequestStamp,
            &'a Path,
            uuid::Uuid,
            &'a Lookup<'_, '_>,
        ),
    ) -> Self {
        Self(lookup.document(owner, path) == Some(stamp.core) && content_version == stamp.buffer)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct OriginCurrent(pub(crate) bool);

impl<'a> From<(&'a LspOrigin, &'a Path, uuid::Uuid, &'a Lookup<'_, '_>)> for OriginCurrent {
    fn from(
        (origin, path, content_version, lookup): (
            &'a LspOrigin,
            &'a Path,
            uuid::Uuid,
            &'a Lookup<'_, '_>,
        ),
    ) -> Self {
        Self(StampCurrent::from((origin.owner, &origin.stamp, path, content_version, lookup)).0)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DocumentOriginCurrent(pub(crate) bool);

impl<'a> From<(&'a LspOrigin, &'a Path, &'a Lookup<'_, '_>)> for DocumentOriginCurrent {
    fn from((origin, path, lookup): (&'a LspOrigin, &'a Path, &'a Lookup<'_, '_>)) -> Self {
        Self(lookup.document(origin.owner, path).is_some_and(|current| {
            current.document == origin.stamp.core.document
                && current.server == origin.stamp.core.server
                && current.transport == origin.stamp.core.transport
                && current.binding == origin.stamp.core.binding
        }))
    }
}

#[derive(QueryData)]
pub(crate) struct SnapshotView {
    pub(crate) entity: Entity,
    pub(crate) view: &'static FileView,
    pub(crate) editor: EditReadOnly,
    pub(crate) binding: Option<&'static DocumentBinding>,
    pub(crate) synced: Option<&'static LspSynced>,
    pub(crate) unsent: Has<Dirty<LspChangeElapsed>>,
}

#[derive(QueryData)]
pub(crate) struct OpenDocParent {
    pub(crate) doc: &'static OpenDoc,
    pub(crate) parent: &'static ChildOf,
}

pub(crate) struct CapturedBuffers(pub(crate) BufferSnapshot);

impl<'a>
    From<(
        Entity,
        &'a Query<'_, '_, SnapshotView>,
        &'a Query<'_, '_, OpenDocParent>,
    )> for CapturedBuffers
{
    fn from(
        (source, views, documents): (
            Entity,
            &'a Query<'_, '_, SnapshotView>,
            &'a Query<'_, '_, OpenDocParent>,
        ),
    ) -> Self {
        let mut buffers = Vec::new();
        for row in views {
            let document = row.binding.map(|binding| binding.0);
            let mut source_known = !row.editor.core.revision.dirty;
            if let Some(document) = document
                && let Ok(doc_row) = documents.get(document)
                && doc_row.parent.parent() == source
                && row.synced.is_some_and(|synced| {
                    synced.0 == row.editor.core.content_version() && synced.1 == doc_row.doc.version
                })
            {
                source_known = true;
            }
            buffers.push((
                row.entity,
                row.editor.core.content_version(),
                document,
                PathIdentity::resolve(&row.view.path).into(),
                source_known,
            ));
        }
        Self(BufferSnapshot(buffers))
    }
}

#[derive(Clone, Copy)]
pub(super) struct MenuCapabilities<'a, 'w, 's> {
    pub(super) owner: Entity,
    pub(super) path: &'a Path,
    pub(super) lookup: &'a Lookup<'w, 's>,
}

impl From<MenuCapabilities<'_, '_, '_>> for Vec<EditorCapability> {
    fn from(input: MenuCapabilities<'_, '_, '_>) -> Self {
        let Some(key) = input.lookup.key_for(input.owner, input.path) else {
            return Vec::new();
        };
        let Some(server) = input.lookup.server(key) else {
            return Vec::new();
        };
        let Some(client) = input.lookup.transport(server) else {
            return Vec::new();
        };
        let offered = [
            (
                EditorCapability::GotoDeclaration,
                "textDocument/declaration",
            ),
            (
                EditorCapability::GotoTypeDefinition,
                "textDocument/typeDefinition",
            ),
            (
                EditorCapability::GotoImplementation,
                "textDocument/implementation",
            ),
            (EditorCapability::Rename, "textDocument/rename"),
            (EditorCapability::FormatDocument, "textDocument/formatting"),
            (
                EditorCapability::FormatSelection,
                "textDocument/rangeFormatting",
            ),
            (EditorCapability::CodeAction, "textDocument/codeAction"),
        ];
        let mut operations = Vec::new();
        for (operation, method) in offered {
            if client.provides(method) {
                operations.push(operation);
            }
        }
        operations
    }
}
