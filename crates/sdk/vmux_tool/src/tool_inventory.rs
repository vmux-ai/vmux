use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, OperationState, OperationTarget};
use vmux_feature::manifest::{FeatureId, FeatureManifest};

use crate::catalog::Catalog;
use crate::state::{ToolProvider, ToolsSnapshot};
use crate::{ToolProviderBinding, ToolProviderId, ToolStore, ToolTaskSet, ToolsManifest};

mod import;
mod observe;
mod scan;
#[cfg(test)]
mod tests;

pub struct InventoryPlugin;

impl Plugin for InventoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            crate::catalog::CatalogPlugin,
            scan::ScanPlugin,
            observe::ObservePlugin,
            import::ImportPlugin,
        ))
        .add_observer(refresh)
        .add_systems(PostUpdate, observation_wake)
        .configure_sets(
            Update,
            InventorySet
                .after(ToolTaskSet::Cancel)
                .before(ToolTaskSet::Start),
        )
        .configure_sets(
            Update,
            (
                Stage::Bind,
                Stage::ImportStart,
                Stage::ScanBegin,
                Stage::ObserveDrain,
                Stage::ScanStart,
                Stage::ObservePublish,
                Stage::ScanCommit,
                Stage::ImportCommit,
            )
                .chain()
                .in_set(InventorySet),
        )
        .add_systems(Startup, spawn_registry)
        .add_systems(Update, (bind, ApplyDeferred).chain().in_set(Stage::Bind));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Stage {
    Bind,
    ImportStart,
    ScanBegin,
    ObserveDrain,
    ScanStart,
    ObservePublish,
    ScanCommit,
    ImportCommit,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InventorySet;

#[derive(EntityEvent)]
pub struct RefreshRequest {
    #[event_target]
    pub entity: Entity,
    pub refresh_catalogs: bool,
}

fn refresh(
    trigger: On<RefreshRequest>,
    mut registry: Query<(&mut Registry, &mut Catalog)>,
    scans: Query<(), With<Scan>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    let Ok((mut state, mut catalog)) = registry.get_mut(trigger.event().entity) else {
        return;
    };
    if trigger.event().refresh_catalogs {
        state.dirty = true;
        state.refresh_catalogs = true;
        state.generation = state.generation.wrapping_add(1);
        if catalog.loaded {
            catalog.loaded = false;
            catalog.revision = catalog.revision.wrapping_add(1);
        }
    } else if !catalog.loaded && !state.dirty && scans.is_empty() {
        state.dirty = true;
        state.generation = state.generation.wrapping_add(1);
    } else {
        return;
    }
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

fn bind(
    providers: Query<(Entity, &ToolProviderBinding), Without<ToolProviderId>>,
    manifests: Query<(&FeatureId, &FeatureManifest)>,
    mut commands: Commands,
) {
    for (entity, binding) in &providers {
        let Some(manifest) = manifests
            .iter()
            .find_map(|(feature, manifest)| (*feature == binding.feature).then_some(manifest))
        else {
            continue;
        };
        let Some(provider) = manifest.tool_providers.get(binding.index) else {
            continue;
        };
        commands.entity(entity).insert((
            Name::new(format!("{} tool provider", provider.title)),
            ToolProviderId(ToolProvider::new(provider.id.clone())),
        ));
    }
}

fn spawn_registry(registry: Query<Entity, With<Registry>>, mut commands: Commands) {
    if !registry.is_empty() {
        return;
    }
    commands.spawn((
        Name::new("Tool registry"),
        Registry::default(),
        Catalog::default(),
        ToolStore::current(),
        ToolsManifest::default(),
        Sequence::default(),
    ));
}

#[derive(Component)]
pub struct Registry {
    pub dirty: bool,
    pub refresh_catalogs: bool,
    pub generation: u64,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            dirty: false,
            refresh_catalogs: false,
            generation: 1,
        }
    }
}

#[derive(Component)]
pub struct Scan {
    generation: u64,
    refresh_catalogs: bool,
}

#[derive(Component)]
pub struct Manifest {
    original: Option<ToolsManifest>,
    pub desired: ToolsManifest,
}

#[derive(Component)]
struct ScanSnapshot(ToolsSnapshot);

#[derive(Component)]
struct ScanProvider {
    id: ToolProvider,
}

#[derive(Component)]
struct Observed;

#[derive(Component, Default)]
pub struct Sequence(pub u64);

#[derive(Component, Default)]
pub struct PendingToolOperation;

#[derive(Component)]
struct Selected;

fn observation_wake(
    changes: Query<Entity, Or<(Added<Observed>, Added<crate::observation::Finished>)>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    if !changes.is_empty()
        && let Some(wake) = wake
    {
        wake.0.wake_by_ref();
    }
}

#[derive(Component)]
struct Reconciled;

#[derive(Component)]
struct ProjectedCategory(crate::state::ToolCategory);

#[derive(Component)]
struct PendingImport;

#[derive(Component)]
struct ImportWaiting {
    scan: Entity,
}

#[derive(Component)]
struct ImportSink {
    requester: Entity,
    store: Entity,
    provider: Entity,
    id: ToolProvider,
}

#[derive(Component)]
struct ImportRejected(String);

#[derive(Component)]
struct ImportOutcome(Result<String, String>);

#[derive(bevy_ecs::system::SystemParam)]
struct ImportWitness<'w, 's> {
    requests: Query<
        'w,
        's,
        (
            &'static OperationState,
            Option<&'static EntityTarget<ToolStore>>,
            Option<&'static EntityTarget<ToolProviderId>>,
            &'static ImportWaiting,
            Has<crate::ToolOperationFinished>,
        ),
        Without<Scan>,
    >,
    stores: Query<'w, 's, &'static ToolStore>,
    providers: Query<
        'w,
        's,
        &'static ToolProviderId,
        (
            With<crate::observation::Handler>,
            With<crate::observation::PackageProvider>,
        ),
    >,
}

impl ImportWitness<'_, '_> {
    fn valid(
        &self,
        scan: Entity,
        sink: &ImportSink,
        captured: &ToolStore,
        target: Option<&OperationTarget>,
    ) -> bool {
        let Ok((state, store, provider, waiting, finished)) = self.requests.get(sink.requester)
        else {
            return false;
        };
        *state == OperationState::Running
            && !finished
            && waiting.scan == scan
            && store.is_some_and(|store| vmux_ecs::EntityTargetOps(*store).entity() == sink.store)
            && provider.is_some_and(|provider| {
                vmux_ecs::EntityTargetOps(*provider).entity() == sink.provider
            })
            && target.is_some_and(|target| target.entity() == sink.store)
            && self.stores.get(sink.store).ok() == Some(captured)
            && self
                .providers
                .get(sink.provider)
                .is_ok_and(|provider| provider.0 == sink.id)
    }
}

impl From<(&Manifest, &ToolProvider)> for ImportOutcome {
    fn from((manifest, provider): (&Manifest, &ToolProvider)) -> Self {
        let Some(original) = &manifest.original else {
            return Self(Err("tool configuration could not be read".into()));
        };
        let desired_count = manifest
            .desired
            .packages
            .get(provider.id())
            .into_iter()
            .flatten()
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let original_count = original
            .packages
            .get(provider.id())
            .into_iter()
            .flatten()
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let imported = desired_count.saturating_sub(original_count);
        Self(Ok(format!("imported {imported} {} item(s)", provider.id())))
    }
}
