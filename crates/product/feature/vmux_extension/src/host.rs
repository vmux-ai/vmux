use std::time::Duration;

use crate::filesystem::FilesystemPlugin;
use crate::tool::AgentBrowserInstallExtension;
pub use crate::tool::ExtensionToolPlugin;
use crate::{Catalog, CatalogStore, CorePlugin, ExtensionSchedule, Root, Seed};
use bevy::ecs::system::SystemState;
use bevy::prelude::*;
pub(crate) use load::{
    CatalogPermissionsMigration, PreparedExtensions, PreparedRuntimeLoader, PreparedRuntimeSnapshot,
};
use vmux_ecs::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
};
use vmux_ecs::store::{AutoSave, AutoSavePolicy, StorePath};
use vmux_ecs::time::BackoffPolicy;

mod access;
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
        let profile = String::from(vmux_ecs::profile::Profile::current());
        let root_path = vmux_ecs::profile::ProfilePaths::current().extensions();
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
                bevy::log::error!(%error, "failed to prepare extensions; starting without them");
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
            crate::ProfileId(profile.clone()),
        ));
        app.world_mut().spawn((Name::new("Extensions"), prepared));
        app.add_plugins(AgentRequestRoutePlugin::<AgentBrowserInstallExtension>::default())
            .add_plugins((
                FilesystemPlugin,
                crate::catalog::ExtensionCatalogPlugin,
                vmux_ecs::UiStatePlugin::<vmux_api::extension::ExtensionsUiState>::default(),
                bridge::ExtensionBridgePlugin::new(profile, registrations),
                access::AccessPlugin,
                bridge_page::ExtensionBridgePagePlugin,
                method::ExtensionMethodRuntimePlugin,
                broker::ExtensionBrokerPlugin,
                project::ExtensionProjectPlugin,
                tabs::ExtensionTabsPlugin,
                windows::ExtensionWindowsPlugin,
                manager_page::ManagerPagePlugin,
            ))
            .add_systems(
                Update,
                request_install
                    .after(AgentRequestRouteSet)
                    .run_if(on_message::<AgentRequestMessage<AgentBrowserInstallExtension>>),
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

fn request_install(
    mut requests: MessageReader<AgentRequestMessage<AgentBrowserInstallExtension>>,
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
