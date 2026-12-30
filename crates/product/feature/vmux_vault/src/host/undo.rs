use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::{
    ArchiveItem, ArchivePlugin, ArchiveRestored, ArchiveSet, RecentsPlugin, RecordUndo,
    RedoApplied, UndoApplied, UndoPlugin, UndoSet, UndoToastBridgePlugin,
};

use crate::storage::{EntryKind, LocalEntry, VaultRoot};

use super::VaultRegistry;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletedVaultFile {
    pub root: PathBuf,
    pub relative_path: String,
    pub data: Vec<u8>,
    pub mode: u32,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DeleteVaultFileRequest {
    pub root: PathBuf,
    pub relative_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultRecentTarget {
    pub provider: String,
    pub target: String,
}

pub(super) struct VaultUndoPlugin;

impl Plugin for VaultUndoPlugin {
    fn build(&self, app: &mut App) {
        let undo_set = UndoSet::of::<DeletedVaultFile>();
        let archive_set = ArchiveSet::of::<DeletedVaultFile>();
        app.add_plugins((
            UndoPlugin::<DeletedVaultFile>::default(),
            UndoToastBridgePlugin::<DeletedVaultFile>::default(),
            ArchivePlugin::<DeletedVaultFile>::default(),
            RecentsPlugin::<String, VaultRecentTarget>::default(),
        ))
        .add_message::<DeleteVaultFileRequest>()
        .add_systems(Update, delete_file.before(undo_set).before(archive_set))
        .add_systems(
            Update,
            (restore_file, reapply_delete).chain().after(undo_set),
        )
        .add_systems(Update, restore_archived.after(archive_set));
    }
}

fn delete_file(
    mut requests: PopulatedMessageReader<DeleteVaultFileRequest>,
    mut registries: Query<&mut VaultRegistry>,
    mut undo: MessageWriter<RecordUndo<DeletedVaultFile>>,
    mut archive: MessageWriter<ArchiveItem<DeletedVaultFile>>,
) {
    let mut changed = false;
    for request in requests.read() {
        let Ok(existing) =
            LocalEntry::try_from((request.root.as_path(), request.relative_path.as_str()))
        else {
            continue;
        };
        if <()>::try_from(VaultRoot {
            root: &request.root,
            relative: &request.relative_path,
            entry: None,
        })
        .is_err()
        {
            continue;
        }
        let size_bytes = existing.data.len();
        let payload = DeletedVaultFile {
            root: request.root.clone(),
            relative_path: request.relative_path.clone(),
            data: existing.data,
            mode: existing.mode,
        };
        undo.write(RecordUndo {
            label: request.relative_path.clone(),
            payload: payload.clone(),
        });
        archive.write(ArchiveItem {
            label: request.relative_path.clone(),
            payload,
            size_bytes,
        });
        changed = true;
    }
    if changed {
        for mut registry in &mut registries {
            registry.dirty = true;
            registry.generation = registry.generation.wrapping_add(1);
        }
    }
}

fn restore_file(
    mut applied: PopulatedMessageReader<UndoApplied<DeletedVaultFile>>,
    mut registries: Query<&mut VaultRegistry>,
) {
    let mut changed = false;
    for event in applied.read() {
        let deleted = &event.entry.payload;
        let entry = LocalEntry {
            kind: EntryKind::File,
            mode: deleted.mode,
            size: deleted.data.len() as u64,
            modified_secs: 0,
            modified_nanos: 0,
            data: deleted.data.clone(),
            digest: String::new(),
        };
        if <()>::try_from(VaultRoot {
            root: &deleted.root,
            relative: &deleted.relative_path,
            entry: Some(&entry),
        })
        .is_ok()
        {
            changed = true;
        }
    }
    if changed {
        for mut registry in &mut registries {
            registry.dirty = true;
            registry.generation = registry.generation.wrapping_add(1);
        }
    }
}

fn reapply_delete(
    mut applied: PopulatedMessageReader<RedoApplied<DeletedVaultFile>>,
    mut registries: Query<&mut VaultRegistry>,
) {
    let mut changed = false;
    for event in applied.read() {
        let deleted = &event.entry.payload;
        if <()>::try_from(VaultRoot {
            root: &deleted.root,
            relative: &deleted.relative_path,
            entry: None,
        })
        .is_ok()
        {
            changed = true;
        }
    }
    if changed {
        for mut registry in &mut registries {
            registry.dirty = true;
            registry.generation = registry.generation.wrapping_add(1);
        }
    }
}

fn restore_archived(
    mut restored: PopulatedMessageReader<ArchiveRestored<DeletedVaultFile>>,
    mut registries: Query<&mut VaultRegistry>,
) {
    let mut changed = false;
    for event in restored.read() {
        let deleted = &event.entry.payload;
        let entry = LocalEntry {
            kind: EntryKind::File,
            mode: deleted.mode,
            size: deleted.data.len() as u64,
            modified_secs: 0,
            modified_nanos: 0,
            data: deleted.data.clone(),
            digest: String::new(),
        };
        if <()>::try_from(VaultRoot {
            root: &deleted.root,
            relative: &deleted.relative_path,
            entry: Some(&entry),
        })
        .is_ok()
        {
            changed = true;
        }
    }
    if changed {
        for mut registry in &mut registries {
            registry.dirty = true;
            registry.generation = registry.generation.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use vmux_ecs::{
        ArchivedItems, RecentsList, RedoRequest, RestoreLatestArchived, ToastQueue,
        TriggerToastAction, UiEvent, UndoRequest, UndoToast,
    };
    use vmux_test::TempDir;

    use super::super::workflow::selection::SelectionPlugin;
    use super::*;
    use crate::host::VaultWorkflow;
    use crate::state::{VaultConnectionProvider, VaultRepositorySelectRequest};

    #[test]
    fn delete_vault_file_supports_undo_redo_and_archive_restore() {
        let dir = TempDir::new("vmux-vault-undo").unwrap();
        let secret_path = dir
            .write_file("secrets/api.env", "TOKEN=top-secret\n")
            .unwrap();

        let mut app = App::new();
        app.add_plugins(VaultUndoPlugin);
        let registry = app
            .world_mut()
            .spawn(VaultRegistry {
                dirty: false,
                generation: 1,
                ..Default::default()
            })
            .id();

        app.world_mut().write_message(DeleteVaultFileRequest {
            root: dir.path().to_path_buf(),
            relative_path: "secrets/api.env".into(),
        });
        app.update();

        assert!(!secret_path.exists());
        assert!(app.world().get::<VaultRegistry>(registry).unwrap().dirty);
        assert_eq!(
            app.world_mut()
                .query::<&UndoToast<DeletedVaultFile>>()
                .single(app.world())
                .unwrap()
                .entry
                .as_ref()
                .map(|entry| entry.label.as_str()),
            Some("secrets/api.env")
        );
        let archived = app
            .world_mut()
            .query::<&ArchivedItems<DeletedVaultFile>>()
            .single(app.world())
            .unwrap()
            .clone();
        assert_eq!(archived.entries.len(), 1);
        assert_eq!(archived.total_bytes, "TOKEN=top-secret\n".len());

        app.world_mut()
            .write_message(UndoRequest::<DeletedVaultFile>::default());
        app.update();

        assert_eq!(
            fs::read_to_string(&secret_path).unwrap(),
            "TOKEN=top-secret\n"
        );

        app.world_mut()
            .write_message(RedoRequest::<DeletedVaultFile>::default());
        app.update();
        assert!(!secret_path.exists());

        app.world_mut()
            .write_message(RestoreLatestArchived::<DeletedVaultFile>::default());
        app.update();
        assert_eq!(
            fs::read_to_string(&secret_path).unwrap(),
            "TOKEN=top-secret\n"
        );
    }

    #[test]
    fn selecting_vault_repositories_updates_lru_recents() {
        let mut app = App::new();
        app.add_plugins((VaultUndoPlugin, SelectionPlugin));
        let webview = app.world_mut().spawn(VaultWorkflow::default()).id();
        app.world_mut()
            .get_mut::<VaultWorkflow>(webview)
            .unwrap()
            .state
            .provider = Some(VaultConnectionProvider::Github);

        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: VaultRepositorySelectRequest {
                repository: "https://github.com/jun/vault-a.git".into(),
            },
        });
        app.update();
        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: VaultRepositorySelectRequest {
                repository: "https://github.com/jun/vault-b.git".into(),
            },
        });
        app.update();
        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: VaultRepositorySelectRequest {
                repository: "https://github.com/jun/vault-a.git".into(),
            },
        });
        app.update();

        let keys: Vec<String> = app
            .world_mut()
            .query::<&RecentsList<String, VaultRecentTarget>>()
            .single(app.world())
            .unwrap()
            .entries
            .iter()
            .map(|entry| entry.key.clone())
            .collect();
        assert_eq!(
            keys,
            [
                "https://github.com/jun/vault-a.git",
                "https://github.com/jun/vault-b.git",
            ]
        );
    }

    #[test]
    fn delete_vault_file_pushes_undo_toast_and_action_restores_file() {
        let dir = TempDir::new("vmux-vault-undo-toast").unwrap();
        let secret_path = dir
            .write_file("secrets/db.env", "DATABASE_URL=postgres://local\n")
            .unwrap();

        let mut app = App::new();
        app.add_plugins(VaultUndoPlugin);
        app.world_mut().spawn(VaultRegistry::default());

        app.world_mut().write_message(DeleteVaultFileRequest {
            root: dir.path().to_path_buf(),
            relative_path: "secrets/db.env".into(),
        });
        app.update();

        assert!(!secret_path.exists());
        let queue = app
            .world_mut()
            .query::<&ToastQueue>()
            .single(app.world())
            .unwrap()
            .clone();
        assert_eq!(queue.entries.len(), 1);
        assert_eq!(queue.entries[0].title, "secrets/db.env");
        let toast_id = queue.entries[0].id;

        app.world_mut()
            .write_message(TriggerToastAction { id: toast_id });
        app.update();
        app.update();

        assert!(
            app.world_mut()
                .query::<&ToastQueue>()
                .single(app.world())
                .unwrap()
                .entries
                .is_empty()
        );
        assert_eq!(
            fs::read_to_string(&secret_path).unwrap(),
            "DATABASE_URL=postgres://local\n"
        );
    }
}
