use super::LspOrigin;
use crate::lsp::OpenDoc;
use std::path::Path;

use bevy::prelude::*;
use vmux_lsp::Transport;
use vmux_path::PathIdentity;

use super::LspManager;
use crate::lsp::ServerKey;

impl LspManager<'_, '_> {
    pub(crate) fn buffers_current(
        &self,
        origin: &LspOrigin,
        path: &Path,
        targets: &[Entity],
    ) -> bool {
        let Some(operation) = origin.operation else {
            return true;
        };
        let Ok(snapshot) = self.snapshots.get(operation) else {
            return false;
        };
        let wanted = PathIdentity::resolve(path);
        for buffer in &snapshot.0 {
            if buffer.path != wanted.as_path() {
                continue;
            }
            if !buffer.source_known
                || !self
                    .editors
                    .get(buffer.owner)
                    .is_ok_and(|(_, editor)| editor.core.content_version() == buffer.version)
                || !self
                    .views
                    .get(buffer.owner)
                    .is_ok_and(|view| PathIdentity::resolve(&view.path) == wanted)
                || self
                    .bindings
                    .get(buffer.owner)
                    .ok()
                    .map(|binding| binding.document())
                    != buffer.document
            {
                return false;
            }
        }
        for target in targets {
            if !snapshot
                .0
                .iter()
                .any(|buffer| buffer.owner == *target && buffer.path == wanted.as_path())
            {
                return false;
            }
        }
        true
    }

    pub(super) fn document(&self, path: &Path) -> Option<&OpenDoc> {
        let target = PathIdentity::resolve(path);
        let mut found = None;
        for (_, document_path, document, _) in &self.documents {
            if PathIdentity::resolve(&document_path.0) != target {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(document);
        }
        found
    }

    pub(super) fn document_for(&self, owner: Entity, path: &Path) -> Option<&OpenDoc> {
        let binding = self.bindings.get(owner).ok()?;
        let (_, document_path, document, _) = self.documents.get(binding.document()).ok()?;
        if document_path.0 != path {
            return None;
        }
        Some(document)
    }

    pub(super) fn document_key_for(&self, owner: Entity, path: &Path) -> Option<&ServerKey> {
        let binding = self.bindings.get(owner).ok()?;
        let (_, candidate, _, parent) = self.documents.get(binding.document()).ok()?;
        if candidate.0 != path {
            return None;
        }
        Some(self.servers.get(parent.parent()).ok()?.1)
    }

    pub(super) fn server_entity(&self, key: &ServerKey) -> Option<Entity> {
        self.lookup.server(key)
    }

    pub(crate) fn transport_current(&self, server: Entity, identity: Option<uuid::Uuid>) -> bool {
        identity.is_some_and(|identity| self.lookup.transport_current(server, identity))
    }

    pub(super) fn client(&self, key: &ServerKey) -> Option<&Transport> {
        self.lookup.transport(self.server_entity(key)?)
    }
}
