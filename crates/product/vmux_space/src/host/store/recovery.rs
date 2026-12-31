use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::any_with_component;
use bevy_ecs::system::Command;
use vmux_api::icon::StoredPageIcons;
use vmux_contract::layout::{LayoutRestoreCommitted, LayoutRestoreRequest};
use vmux_contract::session::Session;
use vmux_contract::store::{StoreDirty, WorkspaceRestore, WorkspaceStore, WorkspaceStoreValidator};
use vmux_ecs::{CreatedAt, EntityTarget, Loading, OperationBundle, PipelinePlugin, PresentSet};
use vmux_profile::SessionEnvironment;
use vmux_store::{AutoSave, RejectedValidator, Save, State, StorePath};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_window::dialog::{DialogLevel, MessageDialogSpec, NativeDialogPlugin};

use super::LoadStoreSet;
use super::hydration::{DecodeSnapshot, StoreFiles, WorkspaceLoaded};
use super::schema::{STORE_SCHEMA_VERSION, WorkspaceStoreSource};
use crate::platform::{BackupCopied, MAX_STORE_BYTES, ResetBackupPath, WrittenStoreFile};
use vmux_path::BoundedFile;

pub(super) struct WorkspaceRecoveryPlugin;

impl Plugin for WorkspaceRecoveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PipelinePlugin, NativeDialogPlugin))
            .add_systems(Startup, load_on_startup.in_set(LoadStoreSet))
            .add_observer(mark_restore_pending)
            .add_observer(prune_restored)
            .add_observer(restore_children)
            .add_observer(resolve_ready)
            .add_observer(begin_load)
            .add_systems(
                PostUpdate,
                complete_restore
                    .in_set(PresentSet::Layout)
                    .run_if(any_with_component::<RestorePending>),
            );
    }
}

#[derive(Resource)]
pub(super) struct WorkspaceLoadRefused;

pub(super) struct Warning {
    pub(super) message: &'static str,
    pub(super) path: PathBuf,
}

impl Command for Warning {
    type Out = ();

    fn apply(self, world: &mut World) {
        if cfg!(test) || SessionEnvironment::from(()).test {
            return;
        }
        let path = self.path.to_string_lossy();
        let description =
            translate_with(self.message, &[("path", TranslationValue::String(&path))]);
        world.spawn((
            OperationBundle::named("space.store_warning"),
            MessageDialogSpec {
                title: translate("workspace-store-title"),
                description,
                level: DialogLevel::Warning,
                ..Default::default()
            },
        ));
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct RestorePending;

fn prune_restored(
    loaded: On<WorkspaceLoaded>,
    sessions: Query<(), With<Session>>,
    candidates: Query<EntityRef, (With<CreatedAt>, With<ChildOf>)>,
    store: Single<&StorePath, With<AutoSave<WorkspaceStore>>>,
    mut commands: Commands,
) {
    let mut parents = HashMap::<Entity, Vec<Entity>>::new();
    for entity in loaded.entity_map.values().copied() {
        let Ok(candidate) = candidates.get(entity) else {
            continue;
        };
        let expected = if candidate.contains::<Save>() { 3 } else { 2 };
        if candidate.archetype().components().len() != expected {
            continue;
        }
        let Some(child_of) = candidate.get::<ChildOf>() else {
            continue;
        };
        let parent = child_of.parent();
        if sessions.contains(parent) {
            parents.entry(parent).or_default().push(entity);
        }
    }
    if !parents.is_empty() {
        commands.queue(RestoredChildren {
            parents,
            store: store.0.clone(),
        });
    }
}

#[derive(Event)]
struct RestoredChildren {
    parents: HashMap<Entity, Vec<Entity>>,
    store: PathBuf,
}

impl Command for RestoredChildren {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.trigger(self);
    }
}

fn restore_children(
    request: On<RestoredChildren>,
    current: Query<&Children>,
    entities: Query<()>,
    mut commands: Commands,
) {
    let backup = request
        .store
        .with_extension("ron.before-empty-session-children");
    if let Err(error) = BackupCopied::try_from((request.store.as_path(), backup.as_path())) {
        tracing::warn!("Unable to back up workspace before restoring session children: {error}");
        return;
    }
    let mut removed = 0;
    for (parent, children) in &request.parents {
        let discarded = children.iter().copied().collect::<HashSet<_>>();
        let Ok(current) = current.get(*parent) else {
            continue;
        };
        let mut retained = Vec::new();
        for child in current.iter() {
            if !discarded.contains(&child) {
                retained.push(child);
            }
        }
        commands
            .entity(*parent)
            .replace_related::<ChildOf>(&retained);
        for child in children {
            if entities.contains(*child) {
                commands.entity(*child).try_despawn();
                removed += 1;
            }
        }
    }
    if removed > 0 {
        tracing::info!("Removed {removed} empty restored session children");
        commands.trigger(StoreDirty);
    }
}

#[derive(EntityEvent)]
struct RestoreReady {
    #[event_target]
    store: Entity,
}

fn resolve_ready(
    request: On<RestoreReady>,
    mut stores: Query<&mut State, With<AutoSave<WorkspaceStore>>>,
) {
    if let Ok(mut state) = stores.get_mut(request.store) {
        state.phase = vmux_store::Phase::Resolve;
    }
}

fn mark_restore_pending(
    _trigger: On<WorkspaceLoaded>,
    If(store): If<Single<Entity, (With<AutoSave<WorkspaceStore>>, With<Loading>)>>,
    mut restore_requests: MessageWriter<LayoutRestoreRequest>,
    mut commands: Commands,
) {
    commands
        .entity(*store)
        .remove::<Loading>()
        .insert(RestorePending);
    commands.trigger(RestoreReady { store: *store });
    restore_requests.write(LayoutRestoreRequest);
}

fn complete_restore(
    mut committed: PopulatedMessageReader<LayoutRestoreCommitted>,
    mut restore: Single<&mut WorkspaceRestore>,
    mut state: Single<&mut State, With<AutoSave<WorkspaceStore>>>,
    store: Single<Entity, With<RestorePending>>,
    mut commands: Commands,
) {
    committed.clear();
    restore.complete = true;
    state.phase = vmux_store::Phase::Ready;
    commands.entity(*store).remove::<RestorePending>();
}

fn load_on_startup(
    registry: Res<AppTypeRegistry>,
    validators: Query<&WorkspaceStoreValidator>,
    mut restore: Single<&mut WorkspaceRestore>,
    path: Single<&StorePath, With<AutoSave<WorkspaceStore>>>,
    owner: Single<Entity, With<AutoSave<WorkspaceStore>>>,
    mut commands: Commands,
) {
    if SessionEnvironment::from(()).test {
        restore.complete = true;
        restore.store_present = false;
        return;
    }
    let path = &path.0;
    let version = Option::<u32>::from(StoreFiles(path));
    if path.exists() && version.is_some_and(|version| version > STORE_SCHEMA_VERSION) {
        tracing::error!(
            "Refusing newer workspace {:?}; the original store is unchanged.",
            path
        );
        restore.store_present = true;
        commands.insert_resource(WorkspaceLoadRefused);
        commands.write_message(AppExit::error());
        commands.queue(Warning {
            message: "workspace-store-refused",
            path: path.clone(),
        });
        return;
    }
    if let Ok(body) =
        BoundedFile::read_following_symlinks_to_string(path.as_path(), MAX_STORE_BYTES)
    {
        let normalized_body = Option::<String>::from(WorkspaceStoreSource(&body, None));
        let inspect = normalized_body.as_deref().unwrap_or(&body);
        let registry = registry.read();
        if version != Some(STORE_SCHEMA_VERSION)
            || RejectedValidator::from((&validators, &*registry, inspect))
                .0
                .is_some()
            || bool::from(WorkspaceStoreSource(inspect, Some(&*registry)))
        {
            match ResetBackupPath::try_from(StoreFiles(path)).map(|backup| backup.0) {
                Ok(backup) => {
                    tracing::warn!(
                        ?backup,
                        "Preserved an older or incompatible workspace before resetting"
                    );
                    commands.queue(Warning {
                        message: "workspace-store-recovered",
                        path: backup,
                    });
                }
                Err(error) => {
                    tracing::error!(%error, "Cannot preserve workspace {:?}; refusing startup", path);
                    commands.insert_resource(WorkspaceLoadRefused);
                    commands.write_message(AppExit::error());
                    commands.queue(Warning {
                        message: "workspace-store-refused",
                        path: path.clone(),
                    });
                    return;
                }
            }
        }
    }
    if let Ok(body) =
        BoundedFile::read_following_symlinks_to_string(path.as_path(), MAX_STORE_BYTES)
        && let Some(normalized) = Option::<String>::from(WorkspaceStoreSource(&body, None))
    {
        if let Err(error) = WrittenStoreFile::try_from((path.as_path(), normalized.as_str())) {
            tracing::warn!(
                "Failed to remove legacy workspace resources from {:?}: {error}",
                path
            );
        } else {
            tracing::info!("Removed legacy workspace resources from {:?}", path);
        }
    }
    let exists = path.exists();
    restore.store_present = exists;
    if exists {
        tracing::info!("Loading space from {:?}", path);
        let source =
            BoundedFile::read_following_symlinks_to_string(path.as_path(), MAX_STORE_BYTES)
                .ok()
                .and_then(|body| Option::from(StoredPageIcons(&body)))
                .map(|(body, unknown)| {
                    tracing::warn!(?unknown, "Replacing unavailable persisted page icons");
                    body
                });
        commands.queue(WorkspaceLoad {
            source,
            store: *owner,
            path: path.clone(),
        });
    } else {
        restore.complete = true;
    }
}

#[derive(Event)]
pub(super) struct WorkspaceLoad {
    pub(super) source: Option<String>,
    pub(super) store: Entity,
    pub(super) path: PathBuf,
}

impl Command for WorkspaceLoad {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.trigger(self);
    }
}

fn begin_load(
    mut request: On<WorkspaceLoad>,
    mut stores: Query<&mut State, With<AutoSave<WorkspaceStore>>>,
    mut commands: Commands,
) {
    let request = request.event_mut();
    let Ok(mut state) = stores.get_mut(request.store) else {
        return;
    };
    state.phase = vmux_store::Phase::Materialize;
    commands.entity(request.store).insert(Loading);
    commands.queue(DecodeSnapshot {
        target: EntityTarget::new(request.store),
        path: request.path.clone(),
        source: request.source.take(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loaded_event_from_other_store_does_not_clobber_workspace_store_state() {
        let mut app = App::new();
        app.add_message::<LayoutRestoreRequest>()
            .add_observer(resolve_ready)
            .add_observer(mark_restore_pending);

        let store = app
            .world_mut()
            .spawn((AutoSave::<WorkspaceStore>::default(), State::default()))
            .id();
        let mut state = app.world_mut().get_mut::<State>(store).unwrap();
        state.phase = vmux_store::Phase::Failed;
        state.error = Some("disk error".into());

        app.world_mut().trigger(WorkspaceLoaded {
            entity_map: Default::default(),
        });
        app.update();

        assert_eq!(
            app.world().get::<State>(store).unwrap().phase,
            vmux_store::Phase::Failed
        );
        assert!(app.world().get::<RestorePending>(store).is_none());
        assert!(
            app.world()
                .resource::<Messages<LayoutRestoreRequest>>()
                .is_empty()
        );

        app.world_mut().entity_mut(store).insert(Loading);
        app.world_mut().trigger(WorkspaceLoaded {
            entity_map: Default::default(),
        });
        app.update();

        assert_eq!(
            app.world().get::<State>(store).unwrap().phase,
            vmux_store::Phase::Resolve
        );
        assert!(app.world().get::<Loading>(store).is_none());
        assert!(app.world().get::<RestorePending>(store).is_some());
        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<LayoutRestoreRequest>>()
                .drain()
                .count(),
            1
        );
    }
}
