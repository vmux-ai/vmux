use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_contract::LayoutStartupSet;
use vmux_contract::layout::space::Space;
use vmux_contract::layout::stack::Stack;
use vmux_contract::layout::{LayoutRestoreCommitted, LayoutRestoreRequest};
use vmux_contract::store::{
    StoreDirty, WorkspaceRestore, WorkspaceSaveRequest, WorkspaceStore, WorkspaceStored,
};
use vmux_ecs::time::BackoffPolicy;
use vmux_ecs::{EntityTarget, PageMetadata, Uuid};
#[cfg(test)]
use vmux_profile::Paths;
use vmux_profile::{ActiveProfile, ActiveProfileQuery, SessionEnvironment};
use vmux_store::{
    AutoSave, AutoSavePaused, AutoSavePlugin, AutoSavePolicy, AutoSaveSet, Dirty, FilePath, Phase,
    Save, Schema, State, WriteOutcome, WriteRequest,
};

use hydration::{RestoreFailure, WorkspaceHydrationPlugin};
use persistence::{ImmediateSave, WorkspacePersistencePlugin};
use recovery::{WorkspaceLoadRefused, WorkspaceRecoveryPlugin};
use schema::{SchemaPlugin, SnapshotFilter};
use snapshot::{CaptureSnapshot, PendingWrite, WorkspaceSavePlan};

mod commit;
mod hydration;
mod persistence;
mod recovery;
mod schema;
mod snapshot;
#[cfg(test)]
mod tests;

pub(crate) struct WorkspaceStorePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SpawnStoreSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct LoadStoreSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DrainWritesSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DrainOrphansSet;

impl Plugin for WorkspaceStorePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            SchemaPlugin,
            AutoSavePlugin::<WorkspaceStore>::default(),
            WorkspacePersistencePlugin,
            WorkspaceRecoveryPlugin,
            WorkspaceHydrationPlugin,
        ))
        .add_message::<WorkspaceSaveRequest>()
        .add_message::<LayoutRestoreRequest>()
        .add_message::<LayoutRestoreCommitted>()
        .configure_sets(
            Startup,
            (SpawnStoreSet, LoadStoreSet)
                .chain()
                .in_set(LayoutStartupSet::Store),
        )
        .add_systems(
            Startup,
            (
                spawn.in_set(SpawnStoreSet),
                ApplyDeferred.after(SpawnStoreSet).before(LoadStoreSet),
            )
                .in_set(LayoutStartupSet::Store),
        )
        .add_observer(write_autosave)
        .add_observer(forward_dirty)
        .add_systems(
            Update,
            (scope_pages, trigger_saves).chain().before(DrainWritesSet),
        )
        .add_systems(Update, track_hierarchy)
        .add_systems(PostUpdate, sync_gate.before(AutoSaveSet::Apply));
    }
}

fn forward_dirty(_: On<StoreDirty>, mut commands: Commands) {
    commands.trigger(Dirty::<WorkspaceStore>::default());
}

#[derive(Component)]
struct ScopedPage;

fn scope_pages(
    pages: Query<(Entity, Option<&ChildOf>, Has<ScopedPage>, Has<Save>), With<PageMetadata>>,
    retired: Query<Entity, (With<ScopedPage>, Without<PageMetadata>)>,
    stacks: Query<(), With<Stack>>,
    mut commands: Commands,
) {
    for (entity, parent, scoped, saved) in &pages {
        if parent.is_some_and(|parent| stacks.contains(parent.parent())) {
            if !scoped || !saved {
                commands.entity(entity).insert((Save, ScopedPage));
            }
        } else if scoped {
            commands.entity(entity).remove::<(Save, ScopedPage)>();
        }
    }
    for entity in &retired {
        commands.entity(entity).remove::<(Save, ScopedPage)>();
    }
}

fn spawn(
    registry: Res<AppTypeRegistry>,
    profiles: Query<ActiveProfileQuery>,
    mut commands: Commands,
) {
    let components = WorkspaceStored::filter(&registry.read())
        .allow::<Save>()
        .allow::<ChildOf>()
        .allow::<Children>()
        .allow::<Name>();
    let current = profiles.single().ok();
    let path = match current.as_ref() {
        Some(profile) => {
            PathBuf::from(vmux_profile::StoreDirectory(&profile.directories.0)).join("store.ron")
        }
        None => {
            #[cfg(test)]
            {
                PathBuf::from(vmux_profile::StoreDirectory(&Paths::from(()))).join("store.ron")
            }
            #[cfg(not(test))]
            {
                return;
            }
        }
    };
    let mut store = commands.spawn((
        Name::new("Space store"),
        AutoSave::<WorkspaceStore>::default(),
        AutoSavePolicy {
            debounce: Duration::from_millis(500),
            periodic: Some(Duration::from_secs(60)),
            retry: BackoffPolicy::from((Duration::from_secs(60), Duration::from_secs(60))),
        },
        SnapshotFilter { components },
        WorkspaceRestore::default(),
        FilePath(path),
    ));
    if SessionEnvironment::from(()).test {
        store.insert(AutoSavePaused);
    }
    if let Some(profile) = current.map(|current| current.entity) {
        store.insert(EntityTarget::<ActiveProfile>::new(profile));
    }
}

fn sync_gate(
    refused: Option<Res<WorkspaceLoadRefused>>,
    spaces: Query<(), With<Space>>,
    stores: Query<
        (
            Entity,
            &WorkspaceRestore,
            Option<&RestoreFailure>,
            Has<AutoSavePaused>,
        ),
        With<AutoSave<WorkspaceStore>>,
    >,
    mut commands: Commands,
) {
    let blocked = SessionEnvironment::from(()).test || refused.is_some() || spaces.is_empty();
    for (entity, restore, failure, paused) in &stores {
        let should_pause =
            blocked || !restore.complete || failure.is_some_and(|failure| failure.backup.is_none());
        if should_pause && !paused {
            commands.entity(entity).insert(AutoSavePaused);
        } else if !should_pause && paused {
            commands.entity(entity).remove::<AutoSavePaused>();
        }
    }
}

fn write_autosave(
    request: On<WriteRequest<WorkspaceStore>>,
    refused: Option<Res<WorkspaceLoadRefused>>,
    store_states: Query<(&FilePath, &State)>,
    failures: Query<(&FilePath, &RestoreFailure)>,
    stores: Query<(&SnapshotFilter, Has<PendingWrite>), With<AutoSave<WorkspaceStore>>>,
    mut commands: Commands,
) {
    let blocked = SessionEnvironment::from(()).test
        || refused.is_some()
        || store_states
            .iter()
            .any(|(store, state)| store.0 == request.path && state.phase != Phase::Ready)
        || failures.iter().any(|(store, failure)| {
            if store.0 == request.path && failure.backup.is_none() {
                tracing::warn!(
                    "Workspace save blocked until the failed restore can be backed up: {:?}",
                    store.0
                );
                true
            } else {
                false
            }
        });
    if blocked {
        commands.trigger(WriteOutcome::<WorkspaceStore>::from((
            request.entity,
            request.revision,
            Err("Workspace save admission refused the write".into()),
        )));
        return;
    }
    let Ok((filter, pending)) = stores.get(request.entity) else {
        return;
    };
    if request.flush {
        let save = WorkspaceSavePlan {
            exclude_secondary_windows: true,
            components: filter.components.clone(),
        };
        commands.trigger(ImmediateSave {
            request: WorkspaceSaveRequest {
                path: request.path.clone(),
            },
            save: Some(save),
        });
        commands.trigger(WriteOutcome::<WorkspaceStore>::from((
            request.entity,
            request.revision,
            Ok(()),
        )));
        return;
    }
    if pending {
        commands.trigger(WriteOutcome::<WorkspaceStore>::from((
            request.entity,
            request.revision,
            Err("Workspace write already pending".into()),
        )));
        return;
    }
    let save = WorkspaceSavePlan {
        exclude_secondary_windows: true,
        components: filter.components.clone(),
    };
    commands.queue(CaptureSnapshot {
        capture: Uuid(uuid::Uuid::new_v4().to_string()),
        target: EntityTarget::new(request.entity),
        revision: request.revision,
        path: request.path.clone(),
        save,
        commit: false,
    });
}

fn trigger_saves(
    mut requests: PopulatedMessageReader<WorkspaceSaveRequest>,
    store: Single<&SnapshotFilter, With<AutoSave<WorkspaceStore>>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let save = WorkspaceSavePlan {
            exclude_secondary_windows: true,
            components: store.components.clone(),
        };
        commands.trigger(ImmediateSave {
            request: WorkspaceSaveRequest {
                path: request.path.clone(),
            },
            save: Some(save),
        });
    }
}

#[derive(Component, PartialEq, Eq)]
struct HierarchyState {
    name: Option<String>,
    parent: Option<Entity>,
    children: Vec<Entity>,
}

fn track_hierarchy(
    changed: Query<
        Entity,
        (
            With<Save>,
            Or<(
                Added<Save>,
                Changed<Name>,
                Changed<ChildOf>,
                Changed<Children>,
            )>,
        ),
    >,
    nodes: Query<(Option<&Name>, Option<&ChildOf>, Option<&Children>), With<Save>>,
    mut removed_saved: RemovedComponents<Save>,
    mut removed_name: RemovedComponents<Name>,
    mut removed_parent: RemovedComponents<ChildOf>,
    mut removed_children: RemovedComponents<Children>,
    previous: Query<&HierarchyState>,
    mut commands: Commands,
) {
    let mut dirty = false;
    let mut removed = HashSet::new();
    for entity in removed_saved.read() {
        removed.insert(entity);
        commands.entity(entity).try_remove::<HierarchyState>();
        dirty = true;
    }
    let mut touched = HashSet::new();
    for entity in &changed {
        touched.insert(entity);
    }
    for entity in removed_name.read() {
        touched.insert(entity);
    }
    for entity in removed_parent.read() {
        touched.insert(entity);
    }
    for entity in removed_children.read() {
        touched.insert(entity);
    }
    for entity in touched {
        let Ok((name, parent, children)) = nodes.get(entity) else {
            continue;
        };
        if !removed.contains(&entity)
            && previous.get(entity).is_ok_and(|previous| {
                previous.name.as_deref() == name.map(Name::as_str)
                    && previous.parent == parent.map(ChildOf::parent)
                    && match children {
                        Some(children) => children.iter().eq(previous.children.iter().copied()),
                        None => previous.children.is_empty(),
                    }
            })
        {
            continue;
        }
        commands.entity(entity).insert(HierarchyState {
            name: name.map(|name| name.as_str().to_string()),
            parent: parent.map(ChildOf::parent),
            children: children
                .map(|children| children.iter().collect())
                .unwrap_or_default(),
        });
        dirty = true;
    }
    if dirty {
        commands.trigger(StoreDirty);
    }
}
