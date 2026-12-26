use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::error::{BevyError, Result as EcsResult};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde::{Deserialize, Serialize};
use tracing::warn;
use vmux_ecs::store::{
    DocumentFlushRequest, DocumentFormat, DocumentLoaded, DocumentPlugin, DocumentReloadRequest,
    DocumentSaved, DocumentStoreConfig, DocumentStoreError, DocumentStoreSet, DocumentWriteMode,
};
use vmux_ecs::watch::{
    FileWatch, FileWatchBatch, FileWatchPlugin, FileWatchSet, SuppressWatchPath, WatchContentHash,
    WatchTargetFile,
};
use vmux_path::AtomicFile;

use crate::FlagSet;
use crate::model::{
    FlagDefinition, FlagError, FlagIndex, FlagKey, FlagLocalOverrides, FlagType, FlagValue,
    LocalOverrideDirty, MAX_OVERRIDE_FILE_BYTES,
};
use crate::requests::FlagOverrideFailed;

#[vmux_ecs::system_set]
pub enum FlagOverrideSyncSet {
    Reconcile,
    Reload,
    Persist,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct FlagOverrideStore {
    pub path: Option<PathBuf>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
struct FlagOverrideDocument(BTreeMap<String, FlagValue>);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FlagOverrideWatch;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
struct FlagOverrideSyncState {
    loaded_path: Option<PathBuf>,
    #[cfg(feature = "profile")]
    bound_profile_path: Option<PathBuf>,
    has_file_on_disk: bool,
    write_revision: u64,
    reload_pending: bool,
}

#[derive(SystemParam)]
struct FailureSink<'w, 's> {
    failed: MessageWriter<'w, FlagOverrideFailed>,
    commands: Commands<'w, 's>,
}

impl FailureSink<'_, '_> {
    fn emit(&mut self, error: FlagError) {
        let failure = FlagOverrideFailed { error };
        self.failed.write(failure.clone());
        self.commands.trigger(failure);
    }
}

#[derive(Component)]
struct FlagOverrideSyncRuntime;

pub struct FlagOverrideSyncPlugin;

impl Plugin for FlagOverrideSyncPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query::<&FlagOverrideSyncState>()
            .iter(app.world())
            .next()
            .is_some()
        {
            return;
        }
        app.add_plugins((
            FileWatchPlugin,
            DocumentPlugin::<FlagOverrideDocument>::new(DocumentStoreConfig {
                format: DocumentFormat::Json,
                pretty: true,
                trailing_newline: true,
                max_bytes: MAX_OVERRIDE_FILE_BYTES,
                write_mode: DocumentWriteMode::Private,
                recover_corrupt: false,
                auto_load: true,
                auto_save_on_change: false,
                ..Default::default()
            }),
        ))
        .configure_sets(
            Update,
            (FlagOverrideSyncSet::Reconcile, FlagOverrideSyncSet::Reload)
                .chain()
                .after(DocumentStoreSet::Collect)
                .before(FlagSet::Register),
        )
        .configure_sets(
            Update,
            FlagOverrideSyncSet::Persist
                .after(FlagSet::Register)
                .before(FlagSet::Evaluate)
                .before(DocumentStoreSet::Sync),
        )
        .add_systems(
            Update,
            (reconcile_watch, ApplyDeferred)
                .chain()
                .in_set(FlagOverrideSyncSet::Reconcile)
                .before(FileWatchSet::Reconcile),
        )
        .add_systems(
            Update,
            detect_watch_events
                .after(FileWatchSet::Receive)
                .before(FlagOverrideSyncSet::Reload),
        )
        .add_systems(
            Update,
            (apply_loaded, apply_saved, dispatch_reload)
                .chain()
                .in_set(FlagOverrideSyncSet::Reload),
        )
        .add_systems(
            Update,
            persist_local_overrides.in_set(FlagOverrideSyncSet::Persist),
        );
        let world = app.world_mut();
        let runtime = world
            .query_filtered::<Entity, With<FlagOverrideSyncRuntime>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| {
                world
                    .spawn((Name::new("Flag override sync"), FlagOverrideSyncRuntime))
                    .id()
            });
        world
            .entity_mut(runtime)
            .insert(FlagOverrideSyncState::default());
        if world
            .query::<&FlagOverrideStore>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(runtime)
                .insert(FlagOverrideStore::default());
        }
        #[cfg(feature = "profile")]
        app.add_systems(
            Update,
            bind_profile_override_store.before(FlagOverrideSyncSet::Reconcile),
        );
    }
}

#[cfg(feature = "profile")]
fn bind_profile_override_store(
    profiles: Query<vmux_ecs::profile::ActiveProfileQuery>,
    mut stores: Query<&mut FlagOverrideStore>,
    mut states: Query<&mut FlagOverrideSyncState>,
) {
    let Ok(profile) = profiles.single() else {
        return;
    };
    let (Ok(mut store), Ok(mut state)) = (stores.single_mut(), states.single_mut()) else {
        return;
    };
    let next = Some(profile.directories.0.storage().flag_overrides());
    if store.path.is_none() || store.path == state.bound_profile_path {
        if store.path != next {
            store.path = next.clone();
        }
        state.bound_profile_path = next;
    }
}

fn detect_watch_events(
    mut batches: MessageReader<FileWatchBatch>,
    watches: Query<(), With<FlagOverrideWatch>>,
    mut states: Query<&mut FlagOverrideSyncState>,
) {
    let Ok(mut state) = states.single_mut() else {
        return;
    };
    for batch in batches.read() {
        if watches.contains(batch.watcher) {
            state.reload_pending = true;
        }
    }
}

fn reconcile_watch(
    stores: Query<&FlagOverrideStore>,
    mut states: Query<&mut FlagOverrideSyncState>,
    mut doc_configs: Query<&mut DocumentStoreConfig<FlagOverrideDocument>>,
    watches: Query<(Entity, &FlagOverrideWatch)>,
    mut locals: Query<&mut FlagLocalOverrides>,
    mut sink: FailureSink,
) -> EcsResult {
    let (Ok(store), Ok(mut state), Ok(mut doc_config), Ok(mut local)) = (
        stores.single(),
        states.single_mut(),
        doc_configs.single_mut(),
        locals.single_mut(),
    ) else {
        return Ok(());
    };
    if state.loaded_path == store.path {
        return Ok(());
    }
    let had_previous = state.loaded_path.is_some();
    for (entity, _) in &watches {
        sink.commands.entity(entity).despawn();
    }
    state.loaded_path = store.path.clone();
    state.has_file_on_disk = false;
    state.reload_pending = false;

    let Some(path) = store.path.as_deref() else {
        doc_config.path = None;
        if had_previous && !local.0.is_empty() {
            local.0.clear();
        }
        return Ok(());
    };

    if let Err(error) = AtomicFile::ensure_parent(path) {
        let error = FlagError::ReadFailed {
            path: path.display().to_string(),
            reason: error.to_string(),
        };
        sink.emit(error.clone());
        doc_config.path = None;
        return Err(BevyError::warning(format!(
            "flag override directory setup failed ({}): {error}",
            path.display()
        )));
    }

    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        sink.commands.spawn((
            FlagOverrideWatch,
            FileWatch::non_recursive(parent.to_path_buf()),
            WatchTargetFile::new(path),
        ));
    }

    if had_previous && !local.0.is_empty() {
        local.0.clear();
    }
    doc_config.path = Some(path.to_path_buf());
    Ok(())
}

fn dispatch_reload(
    stores: Query<&FlagOverrideStore>,
    mut states: Query<&mut FlagOverrideSyncState>,
    mut reload: MessageWriter<DocumentReloadRequest<FlagOverrideDocument>>,
) {
    let (Ok(store), Ok(mut state)) = (stores.single(), states.single_mut()) else {
        return;
    };
    if !state.reload_pending {
        return;
    }
    state.reload_pending = false;
    if store.path.is_some() {
        reload.write(DocumentReloadRequest::default());
    }
}

fn apply_loaded(
    mut loaded: MessageReader<DocumentLoaded<FlagOverrideDocument>>,
    docs: Query<&FlagOverrideDocument>,
    mut states: Query<&mut FlagOverrideSyncState>,
    index: Res<FlagIndex>,
    definitions: Query<&FlagDefinition>,
    mut locals: Query<&mut FlagLocalOverrides>,
    mut sink: FailureSink,
) {
    let (Ok(doc), Ok(mut state), Ok(mut local)) =
        (docs.single(), states.single_mut(), locals.single_mut())
    else {
        return;
    };
    for event in loaded.read() {
        if state.loaded_path.as_ref() != Some(&event.path) {
            continue;
        }
        match &event.result {
            Ok(()) if !event.existed => {
                if state.has_file_on_disk {
                    state.has_file_on_disk = false;
                    if !local.0.is_empty() {
                        local.0.clear();
                    }
                }
            }
            Ok(()) => {
                state.has_file_on_disk = true;
                let mut validation_error = None;
                for (key, value) in &doc.0 {
                    if !FlagKey(key.clone()).is_valid() {
                        validation_error = Some(FlagError::InvalidKey(key.clone()));
                        break;
                    }
                    if let Some(&entity) = index.0.get(key)
                        && let Ok(definition) = definitions.get(entity)
                    {
                        let expected = FlagType::from(&definition.default);
                        let actual = FlagType::from(value);
                        if expected != actual {
                            validation_error = Some(FlagError::TypeMismatch {
                                key: key.clone(),
                                expected,
                                actual,
                            });
                            break;
                        }
                    }
                }
                if let Some(error) = validation_error {
                    warn!(path = %event.path.display(), "flag override reload rejected: {error}");
                    sink.emit(error);
                    continue;
                }
                if local.0 != doc.0 {
                    local.0 = doc.0.clone();
                }
            }
            Err(DocumentStoreError::Decode(reason)) => {
                let error = FlagError::ParseFailed {
                    path: event.path.display().to_string(),
                    reason: reason.clone(),
                };
                warn!(path = %event.path.display(), "flag override load failed: {error}");
                sink.emit(error);
            }
            Err(error) => {
                let error = FlagError::ReadFailed {
                    path: event.path.display().to_string(),
                    reason: error.to_string(),
                };
                warn!(path = %event.path.display(), "flag override load failed: {error}");
                sink.emit(error);
            }
        }
    }
}

fn apply_saved(
    mut saved: MessageReader<DocumentSaved<FlagOverrideDocument>>,
    mut states: Query<&mut FlagOverrideSyncState>,
    mut sink: FailureSink,
) {
    let Ok(mut state) = states.single_mut() else {
        return;
    };
    for event in saved.read() {
        match &event.result {
            Ok(()) => {
                state.has_file_on_disk = true;
                state.write_revision = state.write_revision.saturating_add(1);
            }
            Err(error) => {
                let error = FlagError::PersistFailed {
                    path: event.path.display().to_string(),
                    reason: error.to_string(),
                };
                warn!(path = %event.path.display(), "flag override persist failed: {error}");
                sink.emit(error);
            }
        }
    }
}

fn persist_local_overrides(
    stores: Query<&FlagOverrideStore>,
    locals: Query<&FlagLocalOverrides>,
    mut dirties: Query<&mut LocalOverrideDirty>,
    mut docs: Query<(
        &mut DocumentStoreConfig<FlagOverrideDocument>,
        &mut FlagOverrideDocument,
    )>,
    mut flush: MessageWriter<DocumentFlushRequest<FlagOverrideDocument>>,
    mut suppressions: MessageWriter<SuppressWatchPath>,
    mut sink: FailureSink,
) -> EcsResult {
    let (Ok(store), Ok(local), Ok(mut dirty), Ok((mut doc_config, mut doc))) = (
        stores.single(),
        locals.single(),
        dirties.single_mut(),
        docs.single_mut(),
    ) else {
        return Ok(());
    };
    if !dirty.0 {
        return Ok(());
    }
    dirty.0 = false;
    let Some(path) = store.path.as_deref() else {
        return Ok(());
    };
    let encoded = match String::try_from(local) {
        Ok(encoded) => encoded,
        Err(error) => {
            let error = FlagError::PersistFailed {
                path: path.display().to_string(),
                reason: error.to_string(),
            };
            sink.emit(error.clone());
            return Err(BevyError::warning(format!(
                "flag override persist failed ({}): {error}",
                path.display()
            )));
        }
    };
    let content_hash = WatchContentHash::from(encoded.as_bytes());
    suppressions.write(SuppressWatchPath::new(path).with_content_hash(content_hash));
    doc_config.path = Some(path.to_path_buf());
    doc.0 = local.0.clone();
    flush.write(DocumentFlushRequest::default());
    Ok(())
}
