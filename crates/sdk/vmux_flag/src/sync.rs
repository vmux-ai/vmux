use std::path::PathBuf;

use bevy_app::{App, Plugin, PreUpdate, Update};
use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};
use tracing::warn;
use vmux_ecs::channel::ChannelSet;
use vmux_ecs::watch::{
    FileWatch, FileWatchEvent, FileWatchEventKind, FileWatchPlugin, FileWatchSet,
};
use vmux_path::{AtomicFile, BoundedFile, PathIdentity};

use crate::FlagSet;
use crate::model::{
    FlagDefinition, FlagError, FlagIndex, FlagLocalOverrides, FlagType, LocalOverrideDirty,
    MAX_OVERRIDE_FILE_BYTES,
};
use crate::requests::FlagOverrideFailed;

#[vmux_ecs::system_set]
pub enum FlagOverrideSyncSet {
    Reconcile,
    Reload,
    Persist,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct FlagOverrideStore {
    pub path: Option<PathBuf>,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FlagOverrideWatch;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
struct FlagOverrideSyncState {
    loaded_path: Option<PathBuf>,
    #[cfg(feature = "profile")]
    bound_profile_path: Option<PathBuf>,
    last_hash: Option<[u8; 32]>,
    write_revision: u64,
    reload_pending: bool,
}

pub struct FlagOverrideSyncPlugin;

impl Plugin for FlagOverrideSyncPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<FlagOverrideSyncState>() {
            return;
        }
        app.add_plugins(FileWatchPlugin)
            .init_resource::<FlagOverrideStore>()
            .init_resource::<FlagOverrideSyncState>()
            .configure_sets(
                Update,
                (FlagOverrideSyncSet::Reconcile, FlagOverrideSyncSet::Reload)
                    .chain()
                    .before(FlagSet::Register),
            )
            .configure_sets(
                Update,
                FlagOverrideSyncSet::Persist
                    .after(FlagSet::Register)
                    .before(FlagSet::Evaluate),
            )
            .add_systems(PreUpdate, detect_watch_events.after(ChannelSet::Drain))
            .add_systems(
                Update,
                (reconcile_watch, ApplyDeferred)
                    .chain()
                    .in_set(FlagOverrideSyncSet::Reconcile)
                    .before(FileWatchSet::Reconcile),
            )
            .add_systems(Update, reload_from_disk.in_set(FlagOverrideSyncSet::Reload))
            .add_systems(
                Update,
                persist_local_overrides.in_set(FlagOverrideSyncSet::Persist),
            );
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
    mut store: ResMut<FlagOverrideStore>,
    mut state: ResMut<FlagOverrideSyncState>,
) {
    let Ok(profile) = profiles.single() else {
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
    mut events: MessageReader<FileWatchEvent>,
    store: Res<FlagOverrideStore>,
    mut state: ResMut<FlagOverrideSyncState>,
) {
    let Some(path) = store.path.as_deref() else {
        for _ in events.read() {}
        return;
    };
    let target = PathBuf::from(PathIdentity::resolve(path));
    let parent = path
        .parent()
        .map(|dir| PathBuf::from(PathIdentity::resolve(dir)));
    for event in events.read() {
        if event.error.is_some() {
            continue;
        }
        let matched = if event.need_rescan {
            event.paths.is_empty()
                || event.paths.iter().any(|candidate| {
                    let resolved = PathIdentity::resolve(candidate);
                    target.starts_with(resolved.as_path())
                        || resolved.as_path().starts_with(&target)
                        || parent.as_deref().is_some_and(|dir| {
                            dir.starts_with(resolved.as_path())
                                || resolved.as_path().starts_with(dir)
                        })
                })
        } else {
            matches!(
                event.kind,
                FileWatchEventKind::Created
                    | FileWatchEventKind::Modified
                    | FileWatchEventKind::Renamed
                    | FileWatchEventKind::Removed
            ) && event.paths.iter().any(|candidate| {
                let resolved = PathIdentity::resolve(candidate);
                resolved.as_path() == target
                    || parent
                        .as_deref()
                        .is_some_and(|dir| resolved.as_path() == dir)
            })
        };
        if matched {
            state.reload_pending = true;
        }
    }
}

fn reconcile_watch(
    store: Res<FlagOverrideStore>,
    mut state: ResMut<FlagOverrideSyncState>,
    watches: Query<(Entity, &FlagOverrideWatch)>,
    mut local: ResMut<FlagLocalOverrides>,
    mut failed: MessageWriter<FlagOverrideFailed>,
    mut commands: Commands,
) {
    if state.loaded_path == store.path {
        return;
    }
    let had_previous = state.loaded_path.is_some();
    for (entity, _) in &watches {
        commands.entity(entity).despawn();
    }
    state.loaded_path = store.path.clone();
    state.last_hash = None;
    state.reload_pending = false;

    let Some(path) = store.path.as_deref() else {
        if had_previous && !local.0.is_empty() {
            local.0.clear();
        }
        return;
    };

    if let Err(error) = AtomicFile::ensure_parent(path) {
        let failure = FlagOverrideFailed {
            error: FlagError::ReadFailed {
                path: path.display().to_string(),
                reason: error.to_string(),
            },
        };
        warn!(path = %path.display(), "flag override directory setup failed: {}", failure.error);
        failed.write(failure.clone());
        commands.trigger(failure);
        return;
    }

    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        commands.spawn((
            FlagOverrideWatch,
            FileWatch::non_recursive(parent.to_path_buf()),
        ));
    }

    match BoundedFile::read_optional_regular_to_string(path, MAX_OVERRIDE_FILE_BYTES) {
        Ok(Some(content)) => {
            let hash: [u8; 32] = Sha256::digest(content.as_bytes()).into();
            match FlagLocalOverrides::try_from(content.as_str()) {
                Ok(parsed) => {
                    state.last_hash = Some(hash);
                    if *local != parsed {
                        *local = parsed;
                    }
                }
                Err(error) => {
                    let error = match error {
                        FlagError::ParseFailed { reason, .. } => FlagError::ParseFailed {
                            path: path.display().to_string(),
                            reason,
                        },
                        other => other,
                    };
                    warn!(path = %path.display(), "flag override initial load failed: {error}");
                    let failure = FlagOverrideFailed { error };
                    failed.write(failure.clone());
                    commands.trigger(failure);
                }
            }
        }
        Ok(None) => {
            if had_previous && !local.0.is_empty() {
                local.0.clear();
            }
        }
        Err(error) => {
            let failure = FlagOverrideFailed {
                error: FlagError::ReadFailed {
                    path: path.display().to_string(),
                    reason: error.to_string(),
                },
            };
            warn!(path = %path.display(), "flag override initial load failed: {}", failure.error);
            failed.write(failure.clone());
            commands.trigger(failure);
        }
    }
}

fn reload_from_disk(
    store: Res<FlagOverrideStore>,
    mut state: ResMut<FlagOverrideSyncState>,
    index: Res<FlagIndex>,
    definitions: Query<&FlagDefinition>,
    mut local: ResMut<FlagLocalOverrides>,
    mut failed: MessageWriter<FlagOverrideFailed>,
    mut commands: Commands,
) {
    if !state.reload_pending {
        return;
    }
    state.reload_pending = false;
    let Some(path) = store.path.as_deref() else {
        return;
    };
    match BoundedFile::read_optional_regular_to_string(path, MAX_OVERRIDE_FILE_BYTES) {
        Ok(Some(content)) => {
            let hash: [u8; 32] = Sha256::digest(content.as_bytes()).into();
            if state.last_hash == Some(hash) {
                return;
            }
            let parsed = match FlagLocalOverrides::try_from(content.as_str()) {
                Ok(parsed) => parsed,
                Err(error) => {
                    let error = match error {
                        FlagError::ParseFailed { reason, .. } => FlagError::ParseFailed {
                            path: path.display().to_string(),
                            reason,
                        },
                        other => other,
                    };
                    warn!(path = %path.display(), "flag override reload failed: {error}");
                    let failure = FlagOverrideFailed { error };
                    failed.write(failure.clone());
                    commands.trigger(failure);
                    return;
                }
            };
            for (key, value) in &parsed.0 {
                if let Some(&entity) = index.0.get(key)
                    && let Ok(definition) = definitions.get(entity)
                {
                    let expected = FlagType::from(&definition.default);
                    let actual = FlagType::from(value);
                    if expected != actual {
                        let error = FlagError::TypeMismatch {
                            key: key.clone(),
                            expected,
                            actual,
                        };
                        warn!(key = %key, "flag override reload rejected: {error}");
                        let failure = FlagOverrideFailed { error };
                        failed.write(failure.clone());
                        commands.trigger(failure);
                        return;
                    }
                }
            }
            state.last_hash = Some(hash);
            if *local != parsed {
                *local = parsed;
            }
        }
        Ok(None) => {
            state.last_hash = None;
            if !local.0.is_empty() {
                local.0.clear();
            }
        }
        Err(error) => {
            let failure = FlagOverrideFailed {
                error: FlagError::ReadFailed {
                    path: path.display().to_string(),
                    reason: error.to_string(),
                },
            };
            warn!(path = %path.display(), "flag override reload failed: {}", failure.error);
            failed.write(failure.clone());
            commands.trigger(failure);
        }
    }
}

fn persist_local_overrides(
    store: Res<FlagOverrideStore>,
    local: Res<FlagLocalOverrides>,
    mut dirty: ResMut<LocalOverrideDirty>,
    mut state: ResMut<FlagOverrideSyncState>,
    mut failed: MessageWriter<FlagOverrideFailed>,
    mut commands: Commands,
) {
    if !dirty.0 {
        return;
    }
    dirty.0 = false;
    let Some(path) = store.path.as_deref() else {
        return;
    };
    let mut digest = [0u8; 32];
    let outcome = AtomicFile::write_encoded_private(path, &*local, |overrides| {
        let encoded = String::try_from(overrides)?;
        digest = Sha256::digest(encoded.as_bytes()).into();
        Ok::<String, FlagError>(encoded)
    });
    match outcome {
        Ok(()) => {
            state.last_hash = Some(digest);
            state.write_revision = state.write_revision.saturating_add(1);
        }
        Err(error) => {
            let failure = FlagOverrideFailed {
                error: FlagError::PersistFailed {
                    path: path.display().to_string(),
                    reason: error.to_string(),
                },
            };
            warn!(path = %path.display(), "flag override persist failed: {}", failure.error);
            failed.write(failure.clone());
            commands.trigger(failure);
        }
    }
}
