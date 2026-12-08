use bevy::prelude::*;
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use vmux_api::extension::{
    ExtFilterRequest, ExtInstallPhase, ExtInstallProgress, ExtOpenManagerRequest, ExtPinRequest,
    ExtToggleRequest, ExtUninstallRequest, ExtensionsUiState,
};
use vmux_ecs::PageMetadata;
use vmux_ecs::UiStateWrite;
use vmux_layout::LayoutUiStateUpdates;

use crate::host::{Binding, RuntimeIds};
use crate::{Catalog, ExtensionSet, Pin, Toggle, Uninstall};
use vmux_ecs::{OperationError, OperationState, Revision};

pub(crate) struct ExtensionCatalogPlugin;

impl Plugin for ExtensionCatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenManagerRequest>()
            .configure_sets(
                Update,
                ExtensionSet::Step.after(bevy_cef::prelude::UiEventSystems::Flush),
            )
            .add_plugins((
                crate::install::InstallPlugin,
                UiEventPlugin::<(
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
                (finish, project, publish).chain().after(ExtensionSet::Step),
            );

        #[cfg(ui)]
        app.add_systems(Update, open_page);
    }
}

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct OpenManagerRequest;

#[derive(Component, Default)]
pub(crate) struct ExtensionCatalog {
    installing: Vec<ExtInstallProgress>,
    revision: u64,
    root_revision: Option<Revision>,
    root_generation: Option<u64>,
    root_loaded: bool,
    profile: String,
}

pub(crate) struct ExtensionCatalogMut<'a>(pub(crate) &'a mut ExtensionCatalog);

impl ExtensionCatalogMut<'_> {
    fn mark_changed(&mut self) {
        self.0.revision = self.0.revision.wrapping_add(1).max(1);
    }

    pub(crate) fn update_progress(&mut self, progress: ExtInstallProgress) {
        let current = self
            .0
            .installing
            .iter()
            .position(|item| item.key == progress.key);
        if matches!(
            progress.phase,
            ExtInstallPhase::Done | ExtInstallPhase::Failed
        ) {
            if let Some(index) = current {
                self.0.installing.remove(index);
            }
        } else if let Some(index) = current {
            self.0.installing[index] = progress;
        } else {
            self.0.installing.push(progress);
        }
        self.mark_changed();
    }
}

#[derive(Component, Default)]
struct ExtensionSubscriber {
    catalog_revision: u64,
    revision: u64,
    emitted_revision: u64,
    query: String,
}

struct SubscriberOps<'a>(&'a mut ExtensionSubscriber);

impl SubscriberOps<'_> {
    fn filter(&mut self, query: &str) {
        if self.0.query == query {
            return;
        }
        self.0.query = query.to_string();
        self.touch();
    }

    fn synchronize(&mut self, catalog: &ExtensionCatalog) {
        if self.0.catalog_revision == catalog.revision {
            return;
        }
        self.0.catalog_revision = catalog.revision;
        self.touch();
    }

    fn project(&self, base: &ExtensionsUiState) -> ExtensionsUiState {
        let mut state = base.clone();
        state.query = self.0.query.clone();
        let query = self.0.query.trim().to_ascii_lowercase();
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
        state
    }

    fn touch(&mut self) {
        self.0.revision = self.0.revision.wrapping_add(1).max(1);
    }
}

#[derive(Component)]
struct PendingCatalogOperation;

#[derive(Component)]
struct ExtensionCatalogKey(String);

fn spawn(mut commands: Commands) {
    commands.spawn((Name::new("Extension catalog"), ExtensionCatalog::default()));
}

fn page_ready(
    trigger: On<UiInput<vmux_api::PageReady>>,
    pages: Query<(Has<vmux_layout::LayoutCef>, Option<&PageMetadata>)>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let Ok((layout, metadata)) = pages.get(webview) else {
        return;
    };
    let extension = metadata.is_some_and(|metadata| {
        let Some(route) = vmux_api::VmuxRoute::parse(&metadata.url) else {
            return false;
        };
        let Some(expected) = vmux_api::VmuxRoute::parse(vmux_tool::EXTENSIONS_URL) else {
            return false;
        };
        route.same_page(&expected)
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
    trigger: On<UiInput<ExtToggleRequest>>,
    profile: vmux_ecs::profile::CurrentProfile,
    root: Single<Entity, With<Binding>>,
    catalog: Catalog,
    mut commands: Commands,
) {
    let Some(profile) = profile.profile() else {
        return;
    };
    let Some(ticket) = catalog.ticket(*root) else {
        return;
    };
    commands.spawn((
        Toggle::bundle(
            ticket.clone(),
            profile.clone().into_id(),
            trigger.event().payload.clone(),
        ),
        PendingCatalogOperation,
    ));
}

fn uninstall(
    trigger: On<UiInput<ExtUninstallRequest>>,
    profile: vmux_ecs::profile::CurrentProfile,
    root: Single<Entity, With<Binding>>,
    catalog: Catalog,
    mut commands: Commands,
) {
    let Some(profile) = profile.profile() else {
        return;
    };
    let Some(ticket) = catalog.ticket(*root) else {
        return;
    };
    commands.spawn((
        Uninstall::bundle(
            ticket.clone(),
            profile.clone().into_id(),
            trigger.event().payload.clone(),
        ),
        PendingCatalogOperation,
    ));
}

fn pin(
    trigger: On<UiInput<ExtPinRequest>>,
    profile: vmux_ecs::profile::CurrentProfile,
    root: Single<Entity, With<Binding>>,
    catalog: Catalog,
    mut commands: Commands,
) {
    let Some(profile) = profile.profile() else {
        return;
    };
    let Some(ticket) = catalog.ticket(*root) else {
        return;
    };
    let request = trigger.event().payload.clone();
    commands.spawn((
        Pin::bundle(ticket.clone(), profile.clone().into_id(), request.clone()),
        PendingCatalogOperation,
        ExtensionCatalogKey(request.id),
    ));
}

fn finish(
    operations: Query<
        (
            Entity,
            &OperationState,
            Option<&OperationError>,
            Option<&ExtensionCatalogKey>,
        ),
        With<PendingCatalogOperation>,
    >,
    mut catalog: Single<&mut ExtensionCatalog>,
    mut commands: Commands,
) {
    for (entity, state, error, key) in &operations {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if *state == OperationState::Failed
            && let Some(error) = error
        {
            warn!(
                "extension operation failed: {}",
                vmux_ecs::OperationErrorOps(error).message()
            );
            if let Some(key) = key {
                ExtensionCatalogMut(&mut catalog).update_progress(ExtInstallProgress {
                    key: key.0.clone(),
                    phase: ExtInstallPhase::Failed,
                    pct: None,
                    message: vmux_ecs::OperationErrorOps(error).message().into(),
                });
            }
        }
        commands
            .entity(entity)
            .remove::<(PendingCatalogOperation, ExtensionCatalogKey)>();
    }
}

fn project(
    roots: Query<(Entity, &Revision, Has<crate::Loaded>), With<Binding>>,
    source: Catalog,
    profile: vmux_ecs::profile::CurrentProfile,
    mut catalog: Single<&mut ExtensionCatalog>,
) {
    let Some(profile) = profile.profile() else {
        return;
    };
    let profile = profile.clone().into_id();
    let Ok((root, revision, loaded)) = roots.single() else {
        return;
    };
    let generation = source.ticket(root).map(|ticket| ticket.generation);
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
    ExtensionCatalogMut(&mut catalog).mark_changed();
}

fn open_manager(
    _trigger: On<UiInput<ExtOpenManagerRequest>>,
    mut requests: MessageWriter<OpenManagerRequest>,
) {
    requests.write(OpenManagerRequest);
}

fn filter(
    trigger: On<UiInput<ExtFilterRequest>>,
    mut subscribers: Query<&mut ExtensionSubscriber>,
) {
    let Ok(mut subscriber) = subscribers.get_mut(trigger.event().webview) else {
        return;
    };
    SubscriberOps(&mut subscriber).filter(&trigger.event().payload.query);
}

#[cfg(ui)]
fn open_page(
    mut requests: MessageReader<OpenManagerRequest>,
    mut pages: MessageWriter<vmux_layout::stack::OpenRequest>,
) {
    for _ in requests.read() {
        pages.write(vmux_layout::stack::OpenRequest {
            url: Some(vmux_tool::EXTENSIONS_URL.to_string()),
            policy: vmux_layout::stack::OpenPolicy::FocusReusable,
        });
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct PublishSources<'w, 's> {
    roots: Query<
        'w,
        's,
        (
            Entity,
            &'static RuntimeIds,
            &'static crate::host::RuntimeGeneration,
        ),
        With<Binding>,
    >,
    prepared: Query<'w, 's, &'static crate::host::PreparedExtensions>,
    bindings:
        Query<'w, 's, (&'static crate::Id, &'static ChildOf), With<crate::host::RuntimeBinding>>,
    source: Catalog<'w, 's>,
    profile: vmux_ecs::profile::CurrentProfile<'w, 's>,
}

impl PublishSources<'_, '_> {
    fn snapshot(&self, catalog: &ExtensionCatalog) -> ExtensionsUiState {
        let Some(profile) = self.profile.profile() else {
            return ExtensionsUiState {
                installing: catalog.installing.clone(),
                ..Default::default()
            };
        };
        let profile = profile.clone().into_id();
        let Ok((root, runtime, runtime_generation)) = self.roots.single() else {
            return ExtensionsUiState {
                installing: catalog.installing.clone(),
                ..Default::default()
            };
        };
        let generation = self.source.ticket(root).map(|ticket| ticket.generation);
        let mut snapshot = match self.source.snapshot(root) {
            Ok(index) => {
                let mut snapshot = match self.prepared.single() {
                    Ok(prepared) => crate::host::PreparedRuntimeView(prepared)
                        .snapshot(&index, &profile, &runtime.0),
                    Err(_) => Catalog::project_ui_state(&index, &profile, &runtime.0),
                };
                for entry in &index.entries {
                    if !entry.enabled_for(&profile) {
                        continue;
                    }
                    let association = self.source.association(root, &entry.id, &profile);
                    if generation != Some(runtime_generation.0)
                        || !self.bindings.iter().any(|(id, parent)| {
                            id.0 == entry.id && Some(parent.parent()) == association
                        })
                    {
                        snapshot.pending = true;
                    }
                }
                snapshot
            }
            Err(error) => {
                warn!("extension catalog unavailable: {error}");
                ExtensionsUiState {
                    loaded: true,
                    ..Default::default()
                }
            }
        };
        snapshot.loaded = true;
        snapshot.installing = catalog.installing.clone();
        snapshot
    }
}

fn publish(
    catalog: Query<&ExtensionCatalog>,
    sources: PublishSources,
    mut subscribers: Query<(Entity, &mut ExtensionSubscriber)>,
    layout_ui: Query<(), With<LayoutUiStateUpdates>>,
    mut commands: Commands,
) {
    let Ok(catalog) = catalog.single() else {
        return;
    };
    let mut base = None;
    for (entity, mut subscriber) in &mut subscribers {
        let mut ops = SubscriberOps(&mut subscriber);
        ops.synchronize(catalog);
        if ops.0.emitted_revision == ops.0.revision {
            continue;
        }
        let base = base.get_or_insert_with(|| sources.snapshot(catalog));
        let state = ops.project(base);
        commands.trigger(UiStateWrite::<ExtensionsUiState>::from_event(
            entity, &state,
        ));
        if layout_ui.contains(entity) {
            commands.trigger(
                UiStateWrite::<vmux_layout::state::LayoutUiState>::from_event(entity, base),
            );
        }
        ops.0.emitted_revision = ops.0.revision;
    }
}

#[cfg(test)]
mod scheduling_tests {
    use super::*;
    use crate::snapshot::{ExtEntry, Index};
    use vmux_ecs::profile::{ActiveProfile, ProfileDirectories, ProfilePaths};

    #[derive(Resource)]
    struct PendingPin(bool);

    struct UiFixturePlugin;

    impl Plugin for UiFixturePlugin {
        fn build(&self, app: &mut App) {
            app.add_plugins((crate::CorePlugin, ExtensionCatalogPlugin))
                .insert_resource(PendingPin(false))
                .add_message::<vmux_layout::stack::OpenRequest>()
                .add_message::<crate::filesystem::MaterializeRequest>()
                .add_message::<crate::filesystem::MaterializeCompleted>()
                .add_systems(
                    Update,
                    emit.in_set(bevy_cef::prelude::UiEventSystems::Flush),
                );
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
        commands.trigger(UiInput {
            webview: *root,
            payload: ExtPinRequest {
                id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                pinned: true,
            },
        });
    }

    #[test]
    fn a_ui_intent_dispatched_during_flush_starts_metadata_io_in_the_same_update() {
        let profile = vmux_ecs::profile::Profile::current();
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
            ProfileDirectories(ProfilePaths::current()),
        ));
        app.world_mut().spawn((
            Binding,
            crate::Root("/ui-test/extensions".into()),
            crate::Seed(Ok(index)),
        ));
        app.update();
        app.world_mut().resource_mut::<PendingPin>().0 = true;
        app.update();
        let writes: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<crate::WriteTaskRequest>>()
            .drain()
            .collect();
        assert_eq!(writes.len(), 1);
        assert!(
            writes[0].snapshot.entries[0].pinned_for(vmux_ecs::profile::Profile::current().id())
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
                url: vmux_tool::EXTENSIONS_URL.to_string(),
                ..default()
            })
            .id();
        let layout = app.world_mut().spawn(vmux_layout::LayoutCef).id();
        let unrelated = app
            .world_mut()
            .spawn(PageMetadata {
                url: "vmux://settings/".to_string(),
                ..default()
            })
            .id();

        for webview in [extension, layout, unrelated] {
            app.world_mut().trigger(UiInput {
                webview,
                payload: vmux_api::PageReady {},
            });
        }
        app.update();

        assert!(app.world().get::<ExtensionSubscriber>(extension).is_some());
        assert!(app.world().get::<ExtensionSubscriber>(layout).is_some());
        assert!(app.world().get::<ExtensionSubscriber>(unrelated).is_none());
    }
}
