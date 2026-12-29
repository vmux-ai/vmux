use std::path::Path;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_ecs::Dirty;
use vmux_lsp::{DocumentBinding, DocumentPath, Lookup};
use vmux_path::PathIdentity;

use super::{BufferSnapshot, LspOrigin};
use crate::host::editor::{EditReadOnly, FileView};
use crate::host::language::LspChangeElapsed;
use crate::lsp::OpenDoc;

#[derive(QueryData)]
pub(crate) struct WorkspaceView {
    pub(crate) entity: Entity,
    pub(crate) view: &'static FileView,
    pub(crate) editor: EditReadOnly,
    pub(crate) binding: Option<&'static DocumentBinding>,
    pub(crate) unsent: Has<Dirty<LspChangeElapsed>>,
}

#[derive(QueryData)]
pub(crate) struct DocumentEntry {
    pub(crate) path: &'static DocumentPath,
    pub(crate) doc: &'static OpenDoc,
    pub(crate) parent: &'static ChildOf,
}

#[derive(QueryData)]
pub(crate) struct SnapshotEntry {
    pub(crate) snapshot: &'static BufferSnapshot,
}

pub(crate) struct BuffersCurrent(pub(crate) bool);

impl<'a>
    From<(
        &'a LspOrigin,
        &'a Path,
        &'a [Entity],
        &'a Query<'_, '_, SnapshotEntry>,
        &'a Query<'_, '_, WorkspaceView>,
    )> for BuffersCurrent
{
    fn from(
        (origin, path, targets, snapshots, views): (
            &'a LspOrigin,
            &'a Path,
            &'a [Entity],
            &'a Query<'_, '_, SnapshotEntry>,
            &'a Query<'_, '_, WorkspaceView>,
        ),
    ) -> Self {
        let Some(operation) = origin.operation else {
            return Self(true);
        };
        let Ok(entry) = snapshots.get(operation) else {
            return Self(false);
        };
        let snapshot = entry.snapshot;
        let wanted = PathIdentity::resolve(path);
        for (owner, version, document, buffer_path, source_known) in &snapshot.0 {
            if buffer_path != wanted.as_path() {
                continue;
            }
            if !*source_known {
                return Self(false);
            }
            let Ok(row) = views.get(*owner) else {
                return Self(false);
            };
            if row.editor.core.content_version() != *version
                || PathIdentity::resolve(&row.view.path) != wanted
                || row.binding.map(|b| b.0) != *document
            {
                return Self(false);
            }
        }
        for target in targets {
            if !snapshot.0.iter().any(|(owner, _, _, buffer_path, _)| {
                owner == target && buffer_path == wanted.as_path()
            }) {
                return Self(false);
            }
        }
        Self(true)
    }
}

pub(crate) struct DocumentVersionAt(pub(crate) Option<i32>);

impl<'a>
    From<(
        Option<Entity>,
        &'a Path,
        &'a Lookup<'_, '_>,
        &'a Query<'_, '_, DocumentEntry>,
    )> for DocumentVersionAt
{
    fn from(
        (server, path, lookup, documents): (
            Option<Entity>,
            &'a Path,
            &'a Lookup<'_, '_>,
            &'a Query<'_, '_, DocumentEntry>,
        ),
    ) -> Self {
        let target = PathIdentity::resolve(path);
        if let Some(server) = server {
            if lookup.key(server).is_none() {
                return Self(None);
            }
            let mut found = None;
            for entry in documents {
                if entry.parent.parent() != server || PathIdentity::resolve(&entry.path.0) != target
                {
                    continue;
                }
                if found.is_some() {
                    return Self(None);
                }
                found = Some(entry.doc.version);
            }
            return Self(found);
        }
        let mut found = None;
        for entry in documents {
            if PathIdentity::resolve(&entry.path.0) != target {
                continue;
            }
            if found.is_some() {
                return Self(None);
            }
            found = Some(entry.doc.version);
        }
        Self(found)
    }
}
