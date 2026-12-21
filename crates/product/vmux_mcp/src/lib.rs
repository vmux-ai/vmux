#![allow(clippy::type_complexity)]

use bevy_app::{App, Plugin};
pub use cli::McpCliPlugin;
#[cfg(not(target_os = "ios"))]
pub use cli_tools::ToolCliPlugin;
#[cfg(not(target_os = "ios"))]
pub use connection::McpConnectionPlugin;
#[cfg(not(target_os = "ios"))]
pub use connector_tools::ConnectorToolPlugin;
pub use disclosure::ToolDisclosureMode;
pub use dotfiles::*;
pub use mcp::*;
#[cfg(not(target_os = "ios"))]
pub use mcp_config::{
    McpAuthSpec, McpConfigFile, McpConfigScope, McpDisclosure, McpLayerInput, McpResolvedServer,
    McpServerOverride, McpServerPatch, McpServerSpec, McpTrustStore, McpWorkspaceRoot,
};
#[cfg(not(target_os = "ios"))]
pub use mcp_gateway::{ExternalListOutcome, ExternalToolDefinition, McpGateway, McpGatewayHandle};
#[cfg(not(target_os = "ios"))]
pub use mcp_oauth::{McpOauthFlow, McpOauthStatus};
#[cfg(not(target_os = "ios"))]
pub use mcp_proxy::McpProxy;
#[cfg(not(target_os = "ios"))]
pub use mcp_registry::{
    McpApproveTrust, McpDeleteEntry, McpMutationResult, McpRegistryPlugin, McpResolvedServers,
    McpSaveEntry,
};
#[cfg(not(target_os = "ios"))]
pub use mcp_sync::{McpDoctor, McpSync, McpSyncAgent};
use vmux_feature::manifest::FeaturePlugin;
pub use vmux_tool::{
    CONNECTORS_URL, ConnectionSet, ConnectorAccess, ConnectorConnectionCompleted, EXTENSIONS_URL,
    McpRegistryInstalled, McpResolveRequest, McpResolveResult,
};

#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

#[cfg(not(target_os = "ios"))]
mod apply;
mod bridge;
mod cli;
#[cfg(not(target_os = "ios"))]
mod cli_tools;
#[cfg(not(target_os = "ios"))]
mod command_bar;
#[cfg(not(target_os = "ios"))]
mod connection;
#[cfg(not(target_os = "ios"))]
mod connector_remote;
#[cfg(not(target_os = "ios"))]
mod connector_tools;
#[cfg(any(target_os = "ios", target_os = "macos"))]
mod connectors;
pub mod disclosure;
#[cfg(not(target_os = "ios"))]
mod dotfile_inventory;
#[cfg(not(target_os = "ios"))]
mod dotfile_ops;
#[cfg(not(target_os = "ios"))]
mod dotfile_staging;
mod dotfiles;
#[cfg(any(target_os = "ios", target_os = "macos"))]
mod extension;
#[cfg(target_os = "macos")]
mod host;
mod mcp;
#[cfg(not(target_os = "ios"))]
pub mod mcp_config;
#[cfg(not(target_os = "ios"))]
pub mod mcp_gateway;
#[cfg(not(target_os = "ios"))]
mod mcp_inventory;
#[cfg(not(target_os = "ios"))]
pub mod mcp_oauth;
#[cfg(not(target_os = "ios"))]
mod mcp_oauth_storage;
#[cfg(not(target_os = "ios"))]
pub mod mcp_proxy;
#[cfg(not(target_os = "ios"))]
pub mod mcp_registry;
#[cfg(not(target_os = "ios"))]
pub mod mcp_sync;
#[cfg(not(target_os = "ios"))]
mod oauth;
#[cfg(not(target_os = "ios"))]
mod oauth_callback;
#[cfg(target_os = "macos")]
mod open;
#[cfg(target_os = "macos")]
mod presentation;
pub mod protocol;
#[cfg(not(target_os = "ios"))]
mod proxy;
mod request;
#[cfg(any(target_os = "ios", target_os = "macos"))]
mod route;
#[cfg(any(target_os = "ios", target_os = "macos"))]
mod ui;

#[vmux_page::page]
pub struct McpToolsPlugin;

impl Plugin for McpToolsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::<vmux_tool::Feature>::default(),
            FeaturePlugin::<Feature>::default(),
        ));
        #[cfg(any(target_os = "ios", target_os = "macos"))]
        app.add_plugins(ui::ToolsPage::plugin());

        #[cfg(target_os = "macos")]
        app.add_plugins(
            vmux_ecs::page::PageManifestOps(&Self::manifest())
                .plugin()
                .hosted(vmux_ecs::page::HostedPage::subtree(
                    Self::url(),
                    ui::ToolsPage::page().title,
                )),
        );

        app.add_plugins((
            vmux_tool::ToolRuntimePlugin,
            vmux_tool::NpmToolPlugin,
            vmux_tool::HomebrewToolPlugin,
            mcp::McpToolPlugin,
            dotfiles::DotfileToolPlugin,
        ));
        #[cfg(not(target_os = "ios"))]
        app.add_plugins((apply::ApplyPlugin, McpRegistryPlugin));

        #[cfg(not(target_os = "ios"))]
        app.add_plugins(command_bar::CommandBarPlugin);

        #[cfg(target_os = "macos")]
        app.add_plugins(host::ToolHostPlugin);
        #[cfg(not(target_os = "ios"))]
        app.add_plugins(ConnectorToolPlugin);
    }
}
