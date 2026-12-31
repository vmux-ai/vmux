use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use vmux_api::extension::{
    ExtFilterRequest, ExtInstallPhase, ExtInstallProgress, ExtOpenManagerRequest, ExtPinRequest,
    ExtToggleRequest, ExtUninstallRequest, ExtensionsUiState,
};
use vmux_api::{CanonicalRoute, VmuxRoute};
use vmux_contract::layout::projection::ExtensionLayoutProjection;
use vmux_contract::layout::surface::LayoutCef;
use vmux_ecs::{
    OperationError, OperationState, PageMetadata, Revision, UiEvent, UiIpcEventPlugin, UiIpcSet,
    UiPageReady, UiStateWrite,
};

use crate::core::Scope;
use crate::host::{
    Binding, PreparedExtensions, PreparedRuntimeSnapshot, RuntimeBinding, RuntimeGeneration,
    RuntimeIds,
};
use crate::platform::SUPPORTS_MANAGER_PAGE;
use crate::{CatalogSnapshot, ExtensionSet, Loaded, PinBundle, Root, ToggleBundle};

pub(crate) struct ExtensionCatalogPlugin;

impl Plugin for ExtensionCatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenManagerRequest>()
            .configure_sets(Update, ExtensionSet::Step.after(UiIpcSet::Dispatch))
            .add_plugins((
                crate::install::InstallPlugin,
                UiIpcEventPlugin::<(
                    ExtToggleRequest,
                    ExtUninstallRequest,
                    ExtPinRequest,
                    ExtOpenManagerRequest,
                    ExtFilterRequest,
                )>::default(),
            ))
            .add_observer(page_ready)
            .add_observer(toggle)
            .add_observer(uninstall)
            .add_observer(pin)
            .add_observer(open_manager)
            .add_observer(filter)
            .add_systems(Startup, spawn)
            .add_systems(
                Update,
                (
                    finish.run_if(any_with_component::<PendingCatalogOperation>),
                    project.run_if(any_with_component::<Binding>),
                    publish.run_if(any_with_component::<ExtensionSubscriber>),
                )
                    .chain()
                    .after(ExtensionSet::Step),
            );

        if SUPPORTS_MANAGER_PAGE {
            app.add_systems(Update, open_page);
        }
    }
}

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct OpenManagerRequest;

#[derive(Component, Default)]
pub(crate) struct ExtensionCatalog {
    pub(crate) installing: Vec<ExtInstallProgress>,
    pub(crate) revision: u64,
    root_revision: Option<Revision>,
    root_generation: Option<u64>,
    root_loaded: bool,
    profile: String,
}

#[derive(Component, Default)]
struct ExtensionSubscriber {
    catalog_revision: u64,
    revision: u64,
    emitted_revision: u64,
    query: String,
}

#[derive(Component)]
struct PendingCatalogOperation;

#[derive(Component)]
struct ExtensionCatalogKey(String);

fn spawn(mut commands: Commands) {
    commands.spawn((Name::new("Extension catalog"), ExtensionCatalog::default()));
}

fn page_ready(
    trigger: On<UiPageReady>,
    pages: Query<(Has<LayoutCef>, Option<&PageMetadata>)>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok((layout, metadata)) = pages.get(webview) else {
        return;
    };
    let extension = metadata.is_some_and(|metadata| {
        let Ok(route) = VmuxRoute::try_from(metadata.url.as_str()) else {
            return false;
        };
        let extensions_url = format!("{}{}", VmuxRoute::TOOLS_ROOT, vmux_tool::EXTENSIONS_ROUTE);
        let Ok(expected) = VmuxRoute::try_from(extensions_url.as_str()) else {
            return false;
        };
        let left = VmuxRoute::from(CanonicalRoute(&route));
        let right = VmuxRoute::from(CanonicalRoute(&expected));
        left.as_ref().host_str() == right.as_ref().host_str()
            && left.as_ref().path().trim_end_matches('/')
                == right.as_ref().path().trim_end_matches('/')
    });
    if layout || extension {
        commands
            .entity(webview)
            .insert(ExtensionSubscriber::default());
    } else {
        commands.entity(webview).remove::<ExtensionSubscriber>();
    }
}

fn toggle(
    trigger: On<UiEvent<ExtToggleRequest>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    root: Single<(&Root, &Scope), With<Binding>>,
    mut commands: Commands,
) {
    let Ok(current) = profiles.single() else {
        return;
    };
    let (root, scope) = *root;
    if root.0 != scope.0.directory {
        return;
    }
    commands.spawn((
        ToggleBundle::from((
            scope.0.clone(),
            current.profile.0.id().to_string(),
            trigger.event().payload.clone(),
        )),
        PendingCatalogOperation,
    ));
}

fn uninstall(
    trigger: On<UiEvent<ExtUninstallRequest>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    root: Single<(&Root, &Scope), With<Binding>>,
    mut commands: Commands,
) {
    let Ok(current) = profiles.single() else {
        return;
    };
    let (root, scope) = *root;
    if root.0 != scope.0.directory {
        return;
    }
    commands.spawn((
        crate::UninstallBundle::from((
            scope.0.clone(),
            current.profile.0.id().to_string(),
            trigger.event().payload.clone(),
        )),
        PendingCatalogOperation,
    ));
}

fn pin(
    trigger: On<UiEvent<ExtPinRequest>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    root: Single<(&Root, &Scope), With<Binding>>,
    mut commands: Commands,
) {
    let Ok(current) = profiles.single() else {
        return;
    };
    let (root, scope) = *root;
    if root.0 != scope.0.directory {
        return;
    }
    let request = trigger.event().payload.clone();
    commands.spawn((
        PinBundle::from((
            scope.0.clone(),
            current.profile.0.id().to_string(),
            request.clone(),
        )),
        PendingCatalogOperation,
        ExtensionCatalogKey(request.id),
    ));
}

fn finish(
    operations: Populated<
        (
            Entity,
            &OperationState,
            Option<&OperationError>,
            Option<&ExtensionCatalogKey>,
        ),
        With<PendingCatalogOperation>,
    >,
    mut commands: Commands,
) {
    for (entity, state, error, key) in &operations {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if *state == OperationState::Failed
            && let Some(error) = error
        {
            warn!("extension operation failed: {}", error.0.as_str());
            if let Some(key) = key {
                commands.trigger(crate::install::CatalogProgressUpdated(ExtInstallProgress {
                    key: key.0.clone(),
                    phase: ExtInstallPhase::Failed,
                    pct: None,
                    message: error.0.as_str().into(),
                }));
            }
        }
        commands
            .entity(entity)
            .remove::<(PendingCatalogOperation, ExtensionCatalogKey)>();
    }
}

fn project(
    roots: Query<(&Root, &Scope, &Revision, Has<Loaded>), With<Binding>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    mut catalog: Single<&mut ExtensionCatalog>,
) {
    let Ok(current) = profiles.single() else {
        return;
    };
    let profile = current.profile.0.id().to_string();
    let Ok((root, scope, revision, loaded)) = roots.single() else {
        return;
    };
    let generation = (root.0 == scope.0.directory).then_some(scope.0.generation);
    if catalog.root_revision == Some(*revision)
        && catalog.root_generation == generation
        && catalog.root_loaded == loaded
        && catalog.profile == profile
    {
        return;
    }
    catalog.root_revision = Some(*revision);
    catalog.root_generation = generation;
    catalog.root_loaded = loaded;
    catalog.profile = profile;
    catalog.revision = catalog.revision.wrapping_add(1).max(1);
}

fn open_manager(
    _trigger: On<UiEvent<ExtOpenManagerRequest>>,
    mut requests: MessageWriter<OpenManagerRequest>,
) {
    requests.write(OpenManagerRequest);
}

fn filter(
    trigger: On<UiEvent<ExtFilterRequest>>,
    mut subscribers: Query<&mut ExtensionSubscriber>,
) {
    let Ok(mut subscriber) = subscribers.get_mut(trigger.event_target()) else {
        return;
    };
    let query = &trigger.event().payload.query;
    if subscriber.query == *query {
        return;
    }
    subscriber.query.clone_from(query);
    subscriber.revision = subscriber.revision.wrapping_add(1).max(1);
}

fn open_page(
    mut requests: PopulatedMessageReader<OpenManagerRequest>,
    mut pages: MessageWriter<vmux_contract::OpenRequest>,
) {
    for _ in requests.read() {
        pages.write(vmux_contract::OpenRequest {
            url: Some(format!(
                "{}{}",
                VmuxRoute::TOOLS_ROOT,
                vmux_tool::EXTENSIONS_ROUTE
            )),
            policy: vmux_contract::OpenPolicy::FocusReusable,
        });
    }
}

fn publish(
    catalog: Query<&ExtensionCatalog>,
    roots: Query<
        (
            &Root,
            &Scope,
            Option<&CatalogSnapshot>,
            &RuntimeIds,
            &RuntimeGeneration,
        ),
        With<Binding>,
    >,
    prepared: Query<&PreparedExtensions>,
    bindings: Query<(&crate::Id, &ChildOf), With<RuntimeBinding>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    mut subscribers: Query<(Entity, &mut ExtensionSubscriber)>,
    layout_ui: Query<(), With<LayoutCef>>,
    mut commands: Commands,
) {
    let Ok(catalog) = catalog.single() else {
        return;
    };
    let mut base = None;
    for (entity, mut subscriber) in &mut subscribers {
        if subscriber.catalog_revision != catalog.revision {
            subscriber.catalog_revision = catalog.revision;
            subscriber.revision = subscriber.revision.wrapping_add(1).max(1);
        }
        if subscriber.emitted_revision == subscriber.revision {
            continue;
        }
        let base = base.get_or_insert_with(|| {
            let Ok(current) = profiles.single() else {
                return ExtensionsUiState {
                    installing: catalog.installing.clone(),
                    ..Default::default()
                };
            };
            let profile = current.profile.0.id();
            let Ok((root, scope, snap, runtime, runtime_generation)) = roots.single() else {
                return ExtensionsUiState {
                    installing: catalog.installing.clone(),
                    ..Default::default()
                };
            };
            let generation = (root.0 == scope.0.directory).then_some(scope.0.generation);
            let mut snapshot = match snap.map(|s| &s.index) {
                Some(Ok(index)) => {
                    let mut snapshot = ExtensionsUiState::from(PreparedRuntimeSnapshot {
                        runtimes: prepared.single().ok().map(|p| p.0.as_slice()),
                        index,
                        profile,
                        loaded: &runtime.0,
                    });
                    for entry in &index.entries {
                        if !entry.profile_enabled.get(profile).copied().unwrap_or(false) {
                            continue;
                        }
                        let association = snap.and_then(|s| {
                            s.associations
                                .get(&(entry.id.clone(), profile.to_string()))
                                .copied()
                        });
                        if generation != Some(runtime_generation.0)
                            || !bindings.iter().any(|(id, parent)| {
                                id.0 == entry.id && Some(parent.parent()) == association
                            })
                        {
                            snapshot.pending = true;
                        }
                    }
                    snapshot
                }
                Some(Err(error)) => {
                    warn!("extension catalog unavailable: {error}");
                    ExtensionsUiState {
                        loaded: true,
                        ..Default::default()
                    }
                }
                None => {
                    warn!("extension catalog unavailable: extension store is not loaded");
                    ExtensionsUiState {
                        loaded: true,
                        ..Default::default()
                    }
                }
            };
            snapshot.loaded = true;
            snapshot.installing = catalog.installing.clone();
            snapshot
        });
        let mut state = base.clone();
        state.query.clone_from(&subscriber.query);
        let query = subscriber.query.trim().to_ascii_lowercase();
        state.visible = state
            .extensions
            .iter()
            .filter(|extension| {
                query.is_empty()
                    || extension.name.to_ascii_lowercase().contains(&query)
                    || extension.id.to_ascii_lowercase().contains(&query)
                    || extension.version.to_ascii_lowercase().contains(&query)
            })
            .cloned()
            .collect();
        commands.trigger(UiStateWrite::<ExtensionsUiState>::from_event(
            entity, &state,
        ));
        if layout_ui.contains(entity) {
            commands
                .entity(entity)
                .insert(ExtensionLayoutProjection(base.clone()));
        }
        subscriber.emitted_revision = subscriber.revision;
    }
}

#[cfg(test)]
mod scheduling_tests {
    use super::*;
    use crate::snapshot::{ExtEntry, Index};
    use vmux_profile::{ActiveProfile, Paths, ProfileDirectories};
    use vmux_test::{Driver, TestCorePlugins};

    #[derive(Resource)]
    struct PendingPin(bool);

    struct UiFixturePlugin;

    impl Plugin for UiFixturePlugin {
        fn build(&self, app: &mut App) {
            app.add_plugins((
                TestCorePlugins,
                vmux_job::JobsPlugin,
                crate::CorePlugin,
                ExtensionCatalogPlugin,
            ))
            .insert_resource(PendingPin(false))
            .add_message::<vmux_contract::OpenRequest>()
            .add_message::<crate::filesystem::MaterializeRequest>()
            .add_message::<crate::filesystem::MaterializeCompleted>()
            .add_systems(Update, emit.in_set(UiIpcSet::Dispatch));
        }
    }

    fn emit(
        mut pending: ResMut<PendingPin>,
        root: Single<Entity, With<Binding>>,
        mut commands: Commands,
    ) {
        if !pending.0 {
            return;
        }
        pending.0 = false;
        commands.trigger(UiEvent {
            page: *root,
            payload: ExtPinRequest {
                id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                pinned: true,
            },
        });
    }

    #[test]
    fn a_ui_intent_dispatched_during_flush_starts_metadata_io_in_the_same_update() {
        let profile = vmux_profile::Profile::current();
        let mut entry = ExtEntry {
            id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            name: "Example".into(),
            version: "1".into(),
            ..Default::default()
        };
        entry.profile_enabled.insert(profile.id().into(), false);
        let mut index = Index::default();
        index.entries.push(entry);
        let mut app = App::new();
        app.add_plugins(UiFixturePlugin);
        app.world_mut().spawn((
            Name::new("Profile"),
            ActiveProfile(profile),
            ProfileDirectories(Paths::current()),
        ));
        app.world_mut().spawn((
            Binding,
            crate::Root("/ui-test/extensions".into()),
            crate::Seed(Ok(index)),
        ));
        app.update();
        app.world_mut().resource_mut::<PendingPin>().0 = true;
        app.update();
        let writes = Driver(&mut app).drain_messages::<crate::WriteTaskRequest>();
        assert_eq!(writes.len(), 1);
        assert!(
            writes[0].snapshot.entries[0]
                .profile_pinned
                .get(vmux_profile::Profile::current().id())
                .copied()
                .unwrap_or(false)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_ready_subscribes_only_extension_and_layout_pages() {
        let mut app = App::new();
        app.add_observer(page_ready);
        let extension = app
            .world_mut()
            .spawn(PageMetadata {
                url: format!("{}{}", VmuxRoute::TOOLS_ROOT, vmux_tool::EXTENSIONS_ROUTE),
                ..Default::default()
            })
            .id();
        let layout = app.world_mut().spawn(LayoutCef).id();
        let unrelated = app
            .world_mut()
            .spawn(PageMetadata {
                url: "vmux://settings/".to_string(),
                ..Default::default()
            })
            .id();

        for webview in [extension, layout, unrelated] {
            app.world_mut().trigger(UiPageReady { page: webview });
        }
        app.update();

        assert!(app.world().get::<ExtensionSubscriber>(extension).is_some());
        assert!(app.world().get::<ExtensionSubscriber>(layout).is_some());
        assert!(app.world().get::<ExtensionSubscriber>(unrelated).is_none());
    }
}
