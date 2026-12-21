use std::time::Duration;

use crate::filesystem::FilesystemPlugin;
use crate::tool::AgentBrowserInstallExtension;
pub use crate::tool::ExtensionToolPlugin;
use crate::{Catalog, CatalogStore, CorePlugin, ExtensionSchedule, Root, Seed};
use bevy::ecs::system::SystemState;
use bevy::prelude::*;
pub(crate) use load::{
    CatalogPermissionsMigration, PreparedExtensions, PreparedRuntimeLoader, PreparedRuntimeState,
};
use vmux_ecs::agent::{
    AgentCommandResponse, AgentRequestAppExt, AgentRequestMessage, AgentRequestRouteSet,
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
mod model;
mod project;
mod runtime;
mod service_worker_cache;
mod shim;
mod tabs;
mod template;
mod windows;

pub struct ExtensionPlugin;

impl Plugin for ExtensionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtensionToolPlugin);

        assert!(
            app.is_plugin_added::<CorePlugin>(),
            "Native Extension requires CorePlugin in application composition"
        );
        let root_path = vmux_ecs::profile::ProfilePaths::current().extensions();
        let seed = crate::filesystem::FileStore::read(&root_path);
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
                Ok(evidence) => {
                    app.world_mut().entity_mut(root).insert(evidence);
                    app.world_mut().run_schedule(ExtensionSchedule);
                }
                Err(error) => {
                    app.world_mut().entity_mut(root).insert(Seed(Err(error)));
                    app.world_mut().run_schedule(ExtensionSchedule);
                }
            }
        }
        let generation = catalog
            .get(app.world())
            .unwrap()
            .ticket(root)
            .unwrap()
            .generation;
        let initial = catalog.get(app.world()).unwrap().snapshot(root);
        let preparation = initial.and_then(|index| PreparedRuntimeLoader(&index).prepare());
        let prepared = match preparation {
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
        let mut ids = Vec::new();
        for runtime in &prepared.0 {
            ids.push(runtime.extension_id.clone());
            let profile = vmux_ecs::profile::Profile::current();
            let association = catalog.get(app.world()).unwrap().association(
                root,
                &runtime.extension_id,
                profile.id(),
            );
            if let Some(association) = association {
                app.world_mut().spawn((
                    RuntimeBinding,
                    crate::Id(runtime.extension_id.clone()),
                    ChildOf(association),
                ));
            }
        }
        app.world_mut().entity_mut(root).insert((
            AutoSave::<CatalogStore>::default(),
            StorePath::new(root_path),
            AutoSavePolicy::immediate().with_retry(BackoffPolicy::exponential(
                Duration::from_secs(1),
                Duration::from_secs(60),
            )),
            RuntimeIds(ids),
            RuntimeGeneration(generation),
            crate::ProfileId(String::from(vmux_ecs::profile::Profile::current())),
        ));
        app.add_plugins(FilesystemPlugin);
        let profile = String::from(vmux_ecs::profile::Profile::current());
        let conformance_extension = std::env::var("VMUX_EXTENSION_CONFORMANCE_ID").ok();
        let registrations = prepared
            .0
            .iter()
            .map(|runtime| {
                bridge::BridgeRegistration::from((runtime, conformance_extension.as_deref()))
            })
            .collect();
        app.world_mut().spawn((Name::new("Extensions"), prepared));
        app.add_agent_request::<AgentBrowserInstallExtension>()
            .add_plugins((
                crate::catalog::ExtensionCatalogPlugin,
                vmux_ecs::UiStatePlugin::<vmux_api::extension::ExtensionsUiState>::default(),
                bridge::ExtensionBridgePlugin::new(profile, registrations),
                access::AccessPlugin,
                bridge_page::ExtensionBridgePagePlugin,
                method::ExtensionMethodPlugin,
                broker::ExtensionBrokerPlugin,
                project::ExtensionProjectPlugin,
                tabs::ExtensionTabsPlugin,
                windows::ExtensionWindowsPlugin,
                manager_page::ManagerPagePlugin,
            ))
            .add_systems(Update, request_install.after(AgentRequestRouteSet));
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
