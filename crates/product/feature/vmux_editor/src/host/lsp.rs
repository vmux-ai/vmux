use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{Commands, Component};
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::ToolProviderBinding;

pub use vmux_artifact::{activation, activation_io, archive, download, install_io, package_path};
pub use vmux_lsp::{
    DiagnosticsInbox as LspDiagnosticsInbox, DiagnosticsSender as LspDiagnosticsSender,
    ReceivedDiagnostics as PathDiagnostics,
};
pub use vmux_lsp::{Document as OpenDoc, ServerKey};

pub mod catalog;
mod catalog_archive;
mod catalog_runtime;
pub mod client;
pub mod framing;
mod install_runtime;
mod inventory;
pub mod lint;
pub mod manager;
pub mod manager_page;
pub mod purl;
pub mod reader;
pub mod registry;
mod removal;
pub mod semantic;
pub mod server_request;
pub mod store;
pub mod target;
mod tool_runtime;
pub mod uri;
pub mod wire;
pub mod workspace_edit;

pub struct LspPlugin;

impl Plugin for LspPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            vmux_artifact::http::ArtifactHttpPlugin,
        ));
        app.add_plugins((
            registry::RegistryPlugin,
            install_runtime::InstallPlugin,
            catalog::CatalogPlugin,
            inventory::LspInventoryPlugin,
            tool_runtime::LspToolPlugin,
            server_request::ServerRequestPlugin,
            manager::ManagerPlugin,
        ))
        .add_systems(Startup, spawn_tool_provider);
        app.add_plugins(manager_page::ManagerPlugin);
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<vmux_tool::io::ObservationIoPlugin>(),
            "LspPlugin requires vmux_tool::io::ObservationIoPlugin"
        );
    }
}

fn spawn_tool_provider(mut commands: Commands) {
    let provider = commands
        .spawn(ToolProviderBinding::new::<crate::Feature>(0))
        .id();
    commands.entity(provider).insert((
        vmux_tool::observation::Handler,
        vmux_tool::observation::PackageProvider,
    ));
}

#[derive(Component, Clone)]
pub struct LintDiagnosticsSender(
    pub(crate) crossbeam_channel::Sender<(PathBuf, Vec<vmux_ecs::event::FileDiagnostic>)>,
);

#[derive(Component, Clone)]
pub(crate) struct LintDiagnosticsInbox(
    pub(crate) crossbeam_channel::Receiver<(PathBuf, Vec<vmux_ecs::event::FileDiagnostic>)>,
);

pub type PendingMap = Arc<Mutex<HashMap<i64, crossbeam_channel::Sender<serde_json::Value>>>>;
