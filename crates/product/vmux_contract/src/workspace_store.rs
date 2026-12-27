use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_reflect::{GetTypeRegistration, Reflect, TypePath};
use vmux_ecs::Uuid;
use vmux_store::{RegisterDomainPlugin, StoreDomain};

pub enum WorkspaceStore {}

pub type WorkspaceStored = StoreDomain<WorkspaceStore>;

#[derive(Event, Clone, Copy, Debug, Default)]
pub struct StoreDirty;

#[derive(Component, Clone, Copy, Debug, Default)]
#[component(storage = "SparseSet")]
pub struct PageRestore;

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct WorkspaceRestore {
    pub store_present: bool,
    pub complete: bool,
}

#[derive(Message, Clone)]
pub struct WorkspaceSaveRequest {
    pub path: PathBuf,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceCommitRequest {
    pub request_id: Uuid,
    pub requester: Entity,
    pub profile: Entity,
    pub path: PathBuf,
    pub required: Entity,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceCommitCompleted {
    pub request_id: Uuid,
    pub requester: Entity,
    pub profile: Entity,
    pub store: Entity,
    pub path: PathBuf,
    pub revision: u64,
    pub result: Result<(), String>,
}

pub type WorkspaceStoreValidator = vmux_store::StoreValidator;

pub type WorkspaceRestoreValidator = vmux_store::RestoreValidator;

pub type WorkspaceStoreValidators<'w, 's> = vmux_store::StoreValidators<'w, 's>;

#[vmux_ecs::phantom_default]
pub struct WorkspaceStoredPlugin<T>(PhantomData<fn() -> T>);

impl<T> Plugin for WorkspaceStoredPlugin<T>
where
    T: Component + Reflect + TypePath + GetTypeRegistration,
{
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        app.add_plugins(RegisterDomainPlugin::<WorkspaceStore, T>::default());
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::reflect::AppTypeRegistry;
    use vmux_store::{Dirty, Save, SchemaPlugin};

    use super::*;

    #[derive(Component, Reflect)]
    #[reflect(Component)]
    struct Saved;

    #[derive(Component, Reflect)]
    #[reflect(Component)]
    struct Transient;

    #[derive(Resource, Default)]
    struct DirtyCount(u32);

    impl DirtyCount {
        fn record(_: On<Dirty<WorkspaceStore>>, mut count: ResMut<Self>) {
            count.0 += 1;
        }
    }

    #[vmux_store::store(domain = WorkspaceStore, track; Saved)]
    struct WorkspaceSchema;

    #[test]
    fn workspace_store_facade_registers_and_tracks_under_workspace_domain() {
        let mut app = App::new();
        app.add_plugins(SchemaPlugin::<WorkspaceSchema>::default())
            .register_type::<Transient>()
            .init_resource::<DirtyCount>()
            .add_observer(DirtyCount::record);
        let registry = app.world().resource::<AppTypeRegistry>().read();
        let workspace = WorkspaceStored::filter(&registry);
        assert!(workspace.is_allowed::<Saved>());
        assert!(!workspace.is_allowed::<Transient>());
        drop(registry);

        let entity = app.world_mut().spawn((Save, Saved)).id();
        app.update();
        assert_eq!(app.world().resource::<DirtyCount>().0, 1);

        app.add_plugins(WorkspaceStoredPlugin::<Saved>::default());
        app.world_mut().entity_mut(entity).insert(Saved);
        app.update();
        assert_eq!(app.world().resource::<DirtyCount>().0, 2);
    }
}
