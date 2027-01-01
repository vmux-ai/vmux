use std::collections::{HashMap, HashSet};
use std::env;
use std::time::Duration;

use crate::core::Scope;
use crate::filesystem::{FileStore, FilesystemPlugin};
use crate::match_pattern::ExtensionMatchPattern;
use crate::snapshot::Index;
use crate::tool::AgentBrowserInstallExtension;
pub use crate::tool::ExtensionToolPlugin;
use crate::{
    CatalogSnapshot, CatalogStore, CorePlugin, ExtensionSchedule, ExtensionSet, PreparedEvidence,
    ProfileId, Root, Seed,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bridge::{BridgeAuthorization, ExtensionBridgeServer};
use load::LoadedPreparedRuntimes;
pub(crate) use load::{
    CatalogPermissionsMigration, PreparedExtensions, PreparedRuntimeLoader, PreparedRuntimeSnapshot,
};
use vmux_api::extension::ExtensionsUiState;
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
};
use vmux_ecs::time::BackoffPolicy;
use vmux_store::{AutoSave, AutoSavePolicy, FilePath};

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
        for (key, value) in env::vars() {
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
        assert!(
            app.is_plugin_added::<CorePlugin>(),
            "Extension requires CorePlugin"
        );
        let profile = String::from(vmux_profile::Profile::from(()));
        let root_path = vmux_profile::Paths::from(()).data.join("extensions");
        let seed = Index::try_from(FileStore(&root_path));
        let needs_migration = seed.as_ref().is_ok_and(|index| index.migrated);
        let world = app.world_mut();
        let conformance = world
            .get_resource_or_insert_with(|| ExtensionEnvConfig::from(ProcessExtensionEnv))
            .conformance_id
            .clone();
        let root = world
            .spawn((Binding, Root(root_path.clone()), Seed(seed)))
            .id();
        world.run_schedule(ExtensionSchedule);
        if needs_migration
            && let Some(Ok(idx)) = world.get::<CatalogSnapshot>(root).map(|s| s.index.clone())
        {
            match PreparedEvidence::try_from((CatalogPermissionsMigration(&root_path), &idx)) {
                Ok(evidence) => {
                    world.entity_mut(root).insert(evidence);
                }
                Err(error) => {
                    world.entity_mut(root).insert(Seed(Err(error)));
                }
            }
            world.run_schedule(ExtensionSchedule);
        }
        let generation = world
            .get::<Scope>(root)
            .map_or(0, |scope| scope.0.generation);
        let initial = world.get::<CatalogSnapshot>(root).map_or_else(
            || Err("extension store is not loaded".into()),
            |s| s.index.clone(),
        );
        let prepared = match initial
            .and_then(|idx| LoadedPreparedRuntimes::try_from(PreparedRuntimeLoader(&idx)))
        {
            Ok(loaded) => {
                world.entity_mut(root).insert(loaded.evidence);
                world.run_schedule(ExtensionSchedule);
                loaded.extensions
            }
            Err(error) => {
                bevy_log::error!(%error, "failed to prepare extensions; starting without them");
                unsafe { env::remove_var("VMUX_LOAD_EXTENSIONS") };
                PreparedExtensions::default()
            }
        };
        let mut ids = Vec::with_capacity(prepared.0.len());
        let mut registrations = Vec::with_capacity(prepared.0.len());
        for rt in &prepared.0 {
            ids.push(rt.extension_id.clone());
            registrations.push(bridge::BridgeRegistration::from((
                rt,
                conformance.as_deref(),
            )));
        }
        let policy = AutoSavePolicy {
            retry: BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(60))),
            ..AutoSavePolicy::IMMEDIATE
        };
        world.entity_mut(root).insert((
            AutoSave::<CatalogStore>::default(),
            FilePath(root_path),
            policy,
            RuntimeIds(ids),
            RuntimeGeneration(generation),
            ProfileId(profile.clone()),
        ));
        world.spawn((Name::new("Extensions"), prepared));
        app.add_plugins((
            ExtensionToolPlugin,
            AgentRequestRoutePlugin::<AgentBrowserInstallExtension>::default(),
            FilesystemPlugin,
            crate::catalog::ExtensionCatalogPlugin,
            vmux_ecs::UiStatePlugin::<ExtensionsUiState>::default(),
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
        .add_systems(Startup, bind_runtime_associations)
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

fn bind_runtime_associations(
    root: Single<(&CatalogSnapshot, &ProfileId), With<Binding>>,
    prepared: Single<&PreparedExtensions>,
    mut commands: Commands,
) {
    let (catalog, profile) = *root;
    for rt in &prepared.0 {
        if let Some(&assoc) = catalog
            .associations
            .get(&(rt.extension_id.clone(), profile.0.clone()))
        {
            commands.spawn((
                RuntimeBinding,
                crate::Id(rt.extension_id.clone()),
                ChildOf(assoc),
            ));
        }
    }
}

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
        responses.write(AgentCommandResponse::from(request.reply));
    }
}

fn project_access(
    root: Query<
        (
            &Root,
            &Scope,
            &ProfileId,
            &RuntimeGeneration,
            &CatalogSnapshot,
        ),
        With<Binding>,
    >,
    prepared: Query<&PreparedExtensions>,
    bindings: Query<(&crate::Id, &ChildOf), With<RuntimeBinding>>,
    mut servers: Query<&mut ExtensionBridgeServer>,
    mut revoked: MessageWriter<BridgeAuthorizationRevoked>,
) {
    let mut projected = HashMap::new();
    if let Ok((root_dir, scope, profile, generation, catalog)) = root.single()
        && root_dir.0 == scope.0.directory
        && scope.0.generation == generation.0
        && let Ok(snapshot) = &catalog.index
        && let Ok(prepared) = prepared.single()
    {
        for runtime in &prepared.0 {
            let Some(association) = catalog
                .associations
                .get(&(runtime.extension_id.clone(), profile.0.clone()))
                .copied()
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
            if !entry
                .profile_enabled
                .get(&profile.0)
                .copied()
                .unwrap_or(false)
                || entry.source_hash != runtime.source_hash
            {
                continue;
            }
            let grants = entry
                .approved_grants
                .get(&profile.0)
                .cloned()
                .unwrap_or_default();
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
                match ExtensionMatchPattern::try_from(permission.as_str()) {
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
    use crate::{CorePlugin, Root, Seed, Ticket, ToggleBundle, WriteCompleted, WriteTaskRequest};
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
            let ticket = app.world().get::<Scope>(root).unwrap().0.clone();
            app.world_mut()
                .entity_mut(root)
                .insert(RuntimeGeneration(ticket.generation));
            let association = *app
                .world()
                .get::<CatalogSnapshot>(root)
                .unwrap()
                .associations
                .get(&(ID.into(), "personal".into()))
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
        let mut snapshot = fixture
            .app
            .world()
            .get::<CatalogSnapshot>(fixture.root)
            .unwrap()
            .index
            .clone()
            .unwrap();
        assert!(snapshot.entries[0].profile_enabled.contains_key("work"));
        let entry = snapshot.entries.remove(0);
        fixture.apply(crate::InstallBundle::from((
            fixture.ticket.clone(),
            "personal".into(),
            entry,
        )));
        fixture.apply(ToggleBundle::from((
            fixture.ticket.clone(),
            "personal".into(),
            ExtToggleRequest {
                id: ID.into(),
                enabled: true,
                approve_permissions: true,
            },
        )));
        assert!(fixture.authorization().is_none());
    }

    #[test]
    fn replacement_store_generation_cannot_authorize_an_old_prepared_runtime() {
        let mut fixture = Fixture::new();
        assert!(fixture.authorization().is_some());
        let snapshot = fixture
            .app
            .world()
            .get::<CatalogSnapshot>(fixture.root)
            .unwrap()
            .index
            .clone()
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
