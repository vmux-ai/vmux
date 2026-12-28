use std::collections::{HashMap, HashSet};
use std::time::Duration;

use crate::filesystem::FilesystemPlugin;
use crate::match_pattern::ExtensionMatchPattern;
use crate::tool::AgentBrowserInstallExtension;
pub use crate::tool::ExtensionToolPlugin;
use crate::{
    Catalog, CatalogStore, CorePlugin, ExtensionSchedule, ExtensionSet, ProfileId, Root, Seed,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemState;
use bridge::{BridgeAuthorization, ExtensionBridgeServer};
pub(crate) use load::{
    CatalogPermissionsMigration, PreparedExtensions, PreparedRuntimeLoader, PreparedRuntimeSnapshot,
};
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
};
use vmux_ecs::time::BackoffPolicy;
use vmux_store::{AutoSave, AutoSavePolicy, StorePath};

mod bridge;
mod bridge_page;
mod broker;
mod capability;
mod load;
mod manager_page;
pub(crate) mod method;
pub(crate) mod method_plugin;
mod model;
mod project;
mod runtime;
mod service_worker_cache;
mod shim;
mod tabs;
mod template;
mod windows;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtensionEnvConfig {
    pub conformance: bool,
    pub conformance_id: Option<String>,
}

pub(crate) struct ProcessExtensionEnv;

impl From<ProcessExtensionEnv> for ExtensionEnvConfig {
    fn from(_: ProcessExtensionEnv) -> Self {
        let mut config = Self::default();
        for (key, value) in std::env::vars() {
            match key.as_str() {
                "VMUX_EXTENSION_CONFORMANCE" => {
                    config.conformance = cfg!(feature = "conformance") && value == "1";
                }
                "VMUX_EXTENSION_CONFORMANCE_ID" => {
                    config.conformance_id = Some(value);
                }
                _ => {}
            }
        }
        config
    }
}

pub struct ExtensionHostPlugin;

impl Plugin for ExtensionHostPlugin {
    fn build(&self, app: &mut App) {
        let conformance = app
            .world_mut()
            .get_resource_or_insert_with(|| ExtensionEnvConfig::from(ProcessExtensionEnv))
            .conformance_id
            .clone();
        app.add_plugins(ExtensionToolPlugin);
        assert!(
            app.is_plugin_added::<CorePlugin>(),
            "Native Extension requires CorePlugin in application composition"
        );
        let profile = String::from(vmux_profile::Profile::current());
        let root_path = vmux_profile::Paths::current().extensions();
        let seed = crate::filesystem::FileStore(&root_path).read();
        let needs_migration = seed
            .as_ref()
            .is_ok_and(crate::snapshot::Index::requires_save);
        let root = app
            .world_mut()
            .spawn((Binding, Root(root_path.clone()), Seed(seed)))
            .id();
        app.world_mut().run_schedule(ExtensionSchedule);
        let mut catalog = SystemState::<Catalog>::new(app.world_mut());
        if needs_migration && let Ok(index) = catalog.get(app.world()).unwrap().snapshot(root) {
            match CatalogPermissionsMigration(&root_path).migrate(&index) {
                Ok(evidence) => app.world_mut().entity_mut(root).insert(evidence),
                Err(error) => app.world_mut().entity_mut(root).insert(Seed(Err(error))),
            };
            app.world_mut().run_schedule(ExtensionSchedule);
        }
        let (generation, initial) = {
            let state = catalog.get(app.world()).unwrap();
            (state.ticket(root).unwrap().generation, state.snapshot(root))
        };
        let prepared = match initial.and_then(|index| PreparedRuntimeLoader(&index).prepare()) {
            Ok((prepared, evidence)) => {
                app.world_mut().entity_mut(root).insert(evidence);
                app.world_mut().run_schedule(ExtensionSchedule);
                prepared
            }
            Err(error) => {
                bevy_log::error!(%error, "failed to prepare extensions; starting without them");
                unsafe { std::env::remove_var("VMUX_LOAD_EXTENSIONS") };
                PreparedExtensions::default()
            }
        };
        let (mut ids, mut registrations) = (Vec::new(), Vec::new());
        for runtime in &prepared.0 {
            let id = &runtime.extension_id;
            ids.push(id.clone());
            registrations.push(bridge::BridgeRegistration::from((
                runtime,
                conformance.as_deref(),
            )));
            if let Some(association) = catalog
                .get(app.world())
                .unwrap()
                .association(root, id, &profile)
            {
                app.world_mut().spawn((
                    RuntimeBinding,
                    crate::Id(id.clone()),
                    ChildOf(association),
                ));
            }
        }
        let retry = BackoffPolicy::exponential(Duration::from_secs(1), Duration::from_secs(60));
        app.world_mut().entity_mut(root).insert((
            AutoSave::<CatalogStore>::default(),
            StorePath::new(root_path),
            AutoSavePolicy::immediate().with_retry(retry),
            RuntimeIds(ids),
            RuntimeGeneration(generation),
            ProfileId(profile.clone()),
        ));
        app.world_mut().spawn((Name::new("Extensions"), prepared));
        app.add_plugins(AgentRequestRoutePlugin::<AgentBrowserInstallExtension>::default())
            .add_plugins((
                FilesystemPlugin,
                crate::catalog::ExtensionCatalogPlugin,
                vmux_ecs::UiStatePlugin::<vmux_api::extension::ExtensionsUiState>::default(),
                bridge::ExtensionBridgePlugin::new(profile, registrations),
                bridge_page::ExtensionBridgePagePlugin,
                method::ExtensionMethodRuntimePlugin,
                broker::ExtensionBrokerPlugin,
                project::ExtensionProjectPlugin,
                tabs::ExtensionTabsPlugin,
                windows::ExtensionWindowsPlugin,
                manager_page::ManagerPagePlugin,
            ))
            .add_message::<BridgeAuthorizationRevoked>()
            .add_systems(
                Update,
                (
                    request_install.after(AgentRequestRouteSet),
                    project_access.in_set(AccessSet).after(ExtensionSet::Step),
                ),
            );
    }
}

#[derive(Component)]
pub(crate) struct Binding;

#[derive(Component)]
pub(crate) struct RuntimeIds(pub Vec<String>);

#[derive(Component)]
pub(crate) struct RuntimeGeneration(pub u64);

#[derive(Component)]
pub(crate) struct RuntimeBinding;

#[derive(SystemSet, Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct DrainBridgeSet;

#[derive(SystemSet, Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct SyncWindowsSet;

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct AccessSet;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub(super) struct BridgeAuthorizationRevoked(pub(super) String);

fn request_install(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentBrowserInstallExtension>>,
    mut install: MessageWriter<crate::ExtensionInstallRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        install.write(crate::ExtensionInstallRequest {
            source: request.payload.source.clone(),
            requester: None,
        });
        responses.write(request.reply.ok());
    }
}

fn project_access(
    root: Query<(Entity, &ProfileId, &RuntimeGeneration), With<Binding>>,
    prepared: Query<&PreparedExtensions>,
    bindings: Query<(&crate::Id, &ChildOf), With<RuntimeBinding>>,
    catalog: Catalog,
    mut servers: Query<&mut ExtensionBridgeServer>,
    mut revoked: MessageWriter<BridgeAuthorizationRevoked>,
) {
    let mut projected = HashMap::new();
    if let Ok((root, profile, generation)) = root.single()
        && let Some(ticket) = catalog.ticket(root)
        && ticket.generation == generation.0
        && let Ok(snapshot) = catalog.snapshot(root)
        && let Ok(prepared) = prepared.single()
    {
        for runtime in &prepared.0 {
            let Some(association) = catalog.association(root, &runtime.extension_id, &profile.0)
            else {
                continue;
            };
            if !bindings
                .iter()
                .any(|(id, parent)| id.0 == runtime.extension_id && parent.parent() == association)
            {
                continue;
            }
            let Some(entry) = snapshot
                .entries
                .iter()
                .find(|entry| entry.id == runtime.extension_id)
            else {
                continue;
            };
            if !entry.enabled_for(&profile.0) || entry.source_hash != runtime.source_hash {
                continue;
            }
            let grants = entry.grants_for(&profile.0);
            let mut permissions = HashSet::new();
            for permission in &grants.permissions {
                if runtime.granted_permissions.contains(permission) {
                    permissions.insert(permission.clone());
                }
            }
            let mut host_permissions = Vec::new();
            let mut valid = true;
            for permission in &grants.host_permissions {
                if !runtime.granted_host_permissions.contains(permission) {
                    continue;
                }
                match ExtensionMatchPattern::parse(permission) {
                    Ok(permission) => host_permissions.push(permission),
                    Err(_) => {
                        valid = false;
                        break;
                    }
                }
            }
            if !valid {
                continue;
            }
            projected.insert(
                entry.id.clone(),
                BridgeAuthorization {
                    permissions,
                    host_permissions,
                    conformance: false,
                },
            );
        }
    }
    for mut server in &mut servers {
        let mut next = projected.clone();
        for (id, authorization) in &mut next {
            authorization.conformance = server.conformance.contains(id);
        }
        for (id, before) in &server.authorizations {
            if next.get(id) != Some(before) {
                revoked.write(BridgeAuthorizationRevoked(id.clone()));
            }
        }
        server.authorizations = next;
    }
}

#[cfg(test)]
mod tests {
    use super::bridge::ExtensionBridgeServer;
    use super::runtime::PreparedRuntime;
    use super::*;
    use crate::snapshot::{ExtEntry, ExtensionGrants, Index};
    use crate::{CorePlugin, Root, Seed, Ticket, Toggle, WriteCompleted, WriteTaskRequest};
    use bevy_ecs::system::SystemState;
    use vmux_api::extension::{ExtToggleRequest, ExtUninstallRequest};
    use vmux_ecs::time::TimePlugin;

    const ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    struct Fixture {
        app: App,
        root: Entity,
        server: Entity,
        ticket: Ticket,
    }

    impl Fixture {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, CorePlugin))
                .add_message::<BridgeAuthorizationRevoked>()
                .add_systems(
                    Update,
                    project_access.in_set(AccessSet).after(ExtensionSet::Step),
                );
            let mut entry = ExtEntry {
                id: ID.into(),
                name: "Example".into(),
                version: "1".into(),
                source_hash: "source-hash".into(),
                permissions: vec!["storage".into()],
                optional_permissions: vec!["history".into()],
                ..Default::default()
            };
            for profile in ["personal", "work"] {
                entry.profile_enabled.insert(profile.into(), true);
                entry.approved_grants.insert(
                    profile.into(),
                    ExtensionGrants {
                        permissions: vec!["storage".into(), "history".into()],
                        host_permissions: Vec::new(),
                    },
                );
            }
            let mut index = Index::default();
            index.entries.push(entry);
            let root = app
                .world_mut()
                .spawn((
                    Binding,
                    Root("/extensions".into()),
                    Seed(Ok(index)),
                    ProfileId("personal".into()),
                ))
                .id();
            app.update();
            let mut state = SystemState::<Catalog>::new(app.world_mut());
            let ticket = state
                .get(app.world())
                .unwrap()
                .ticket(root)
                .unwrap()
                .clone();
            app.world_mut()
                .entity_mut(root)
                .insert(RuntimeGeneration(ticket.generation));
            let association = state
                .get(app.world())
                .unwrap()
                .association(root, ID, "personal")
                .unwrap();
            app.world_mut()
                .spawn((RuntimeBinding, crate::Id(ID.into()), ChildOf(association)));
            let mut runtime = PreparedRuntime::fixture(ID, "runtime");
            runtime.granted_permissions = vec!["storage".into(), "history".into()];
            app.world_mut().spawn(PreparedExtensions(vec![runtime]));
            let server = app
                .world_mut()
                .spawn(ExtensionBridgeServer::start("personal", [ID]).unwrap())
                .id();
            app.update();
            Self {
                app,
                root,
                server,
                ticket,
            }
        }

        fn authorization(&self) -> Option<&BridgeAuthorization> {
            self.app
                .world()
                .get::<ExtensionBridgeServer>(self.server)
                .unwrap()
                .authorizations
                .get(ID)
        }

        fn apply<B: Bundle>(&mut self, request: B) {
            self.app.world_mut().spawn(request);
            self.app.update();
            let write = self
                .app
                .world_mut()
                .resource_mut::<Messages<WriteTaskRequest>>()
                .drain()
                .next()
                .unwrap();
            self.app.world_mut().write_message(WriteCompleted {
                ticket: write.ticket,
                operation: write.operation,
                revision: write.revision,
                result: Ok(()),
            });
            self.app.update();
        }
    }

    #[test]
    fn current_profile_grants_and_removal_restrict_an_already_loaded_bridge() {
        let mut fixture = Fixture::new();
        assert!(
            fixture
                .authorization()
                .unwrap()
                .permissions
                .contains("history")
        );
        fixture.apply(crate::GrantBundle::from((
            fixture.ticket.clone(),
            "personal".into(),
            ID.into(),
            ExtensionGrants {
                permissions: vec!["storage".into()],
                host_permissions: Vec::new(),
            },
        )));
        assert!(
            fixture
                .authorization()
                .unwrap()
                .permissions
                .contains("storage")
        );
        assert!(
            !fixture
                .authorization()
                .unwrap()
                .permissions
                .contains("history")
        );
        fixture.apply(crate::UninstallBundle::from((
            fixture.ticket.clone(),
            "personal".into(),
            ExtUninstallRequest { id: ID.into() },
        )));
        assert!(fixture.authorization().is_none());
        let mut state = SystemState::<Catalog>::new(fixture.app.world_mut());
        assert!(
            state
                .get(fixture.app.world())
                .unwrap()
                .snapshot(fixture.root)
                .unwrap()
                .entries[0]
                .installed_for("work")
        );
        let entry = state
            .get(fixture.app.world())
            .unwrap()
            .snapshot(fixture.root)
            .unwrap()
            .entries
            .remove(0);
        fixture.apply(crate::InstallBundle::from((
            fixture.ticket.clone(),
            "personal".into(),
            entry,
        )));
        fixture.apply(Toggle::bundle(
            fixture.ticket.clone(),
            "personal".into(),
            ExtToggleRequest {
                id: ID.into(),
                enabled: true,
                approve_permissions: true,
            },
        ));
        assert!(fixture.authorization().is_none());
    }

    #[test]
    fn replacement_store_generation_cannot_authorize_an_old_prepared_runtime() {
        let mut fixture = Fixture::new();
        assert!(fixture.authorization().is_some());
        let mut state = SystemState::<Catalog>::new(fixture.app.world_mut());
        let snapshot = state
            .get(fixture.app.world())
            .unwrap()
            .snapshot(fixture.root)
            .unwrap();
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.root)
            .insert(Seed(Ok(snapshot)));
        fixture.app.update();
        assert!(fixture.authorization().is_none());
    }
}
