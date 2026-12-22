use super::ReqKind;
use crate::EditorSettings;
use crate::lsp::registry::ServerSpec;
use crate::lsp::uri::LspFileUri;
use std::path::Path;

use bevy_ecs::prelude::*;
use vmux_path::PathIdentity;

use super::{BufferSnapshot, BufferStamp, LspLine, LspManager, LspOrigin, RequestStamp};

impl LspManager<'_, '_> {
    pub(super) fn uri_for(path: &Path) -> Option<String> {
        LspFileUri::try_from(path).ok().map(|uri| uri.0)
    }

    pub(super) fn server_overrides(
        settings: &EditorSettings,
    ) -> std::collections::BTreeMap<String, ServerSpec> {
        settings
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

    pub(super) fn line_len_utf16(&self, entity: Entity, path: &Path, line: u32) -> u32 {
        let text = match self.editors.get(entity) {
            Ok((_, editor)) => LspLine::from_rope(&editor.core.buffer.rope, line),
            Err(_) => LspLine::read(path, line),
        };
        text.utf16_col(u32::MAX)
    }

    pub(super) fn stamp_current(&self, owner: Entity, stamp: &RequestStamp) -> bool {
        self.views
            .get(owner)
            .is_ok_and(|view| self.lookup.document(owner, &view.path) == Some(stamp.core))
            && self
                .editors
                .get(owner)
                .is_ok_and(|(_, editor)| editor.core.content_version() == stamp.buffer)
    }

    pub(crate) fn origin_current(&self, origin: &LspOrigin) -> bool {
        self.stamp_current(origin.owner, &origin.stamp)
    }

    pub(crate) fn origin_document_current(&self, origin: &LspOrigin) -> bool {
        self.views.get(origin.owner).is_ok_and(|view| {
            self.lookup
                .document(origin.owner, &view.path)
                .is_some_and(|current| {
                    current.document == origin.stamp.core.document
                        && current.server == origin.stamp.core.server
                        && current.transport == origin.stamp.core.transport
                        && current.binding == origin.stamp.core.binding
                })
        })
    }

    pub(super) fn buffer_snapshot(&self, source: Entity) -> BufferSnapshot {
        let mut buffers = Vec::new();
        for (owner, editor) in &self.editors {
            let Ok(view) = self.views.get(owner) else {
                continue;
            };
            let document = self.bindings.get(owner).ok().map(|binding| binding.0);
            let mut source_known = !editor.core.revision.dirty;
            if let Some(document) = document
                && let Ok((_, _, document_state, parent)) = self.documents.get(document)
                && parent.parent() == source
                && self.synced.get(owner).is_ok_and(|synced| {
                    synced.0 == editor.core.content_version() && synced.1 == document_state.version
                })
            {
                source_known = true;
            }
            buffers.push(BufferStamp {
                owner,
                version: editor.core.content_version(),
                document,
                path: PathIdentity::resolve(&view.path).into(),
                source_known,
            });
        }
        BufferSnapshot(buffers)
    }

    pub(super) fn request_buffers(&self, kind: &ReqKind, source: Entity) -> Option<BufferSnapshot> {
        matches!(kind, ReqKind::Rename { .. } | ReqKind::CodeAction)
            .then(|| self.buffer_snapshot(source))
    }
}
