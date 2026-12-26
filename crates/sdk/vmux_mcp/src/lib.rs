#[cfg(feature = "ui")]
use bevy_app::{App, Plugin};
#[cfg(feature = "host")]
pub use cli::McpCliPlugin;
#[cfg(feature = "host")]
pub use cli_tools::ToolCliPlugin;
#[cfg(feature = "host")]
pub use connection::McpConnectionPlugin;
#[cfg(feature = "host")]
pub use connector_tools::ConnectorToolPlugin;
#[cfg(feature = "host")]
pub use disclosure::ToolDisclosureMode;
pub use dotfiles::*;
pub use mcp::*;
#[cfg(feature = "host")]
pub use mcp_config::{
    McpAuthSpec, McpConfigError, McpConfigFile, McpConfigScope, McpDisclosure, McpLayerInput,
    McpResolvedServer, McpServerOverride, McpServerPatch, McpServerSpec, McpTrustStore,
    McpWorkspaceRoot,
};
#[cfg(feature = "host")]
pub use mcp_gateway::{
    ExternalListOutcome, ExternalToolDefinition, McpGateway, McpGatewayError, McpGatewayHandle,
};
#[cfg(feature = "host")]
pub use mcp_oauth::{McpOauthError, McpOauthFlow, McpOauthStatus};
#[cfg(feature = "host")]
pub use mcp_proxy::{McpProxy, McpProxyError};
#[cfg(feature = "host")]
pub use mcp_registry::{
    McpApproveTrust, McpDeleteEntry, McpMutationOutcome, McpRegistryPlugin, McpResolvedServers,
    McpSaveEntry,
};
#[cfg(feature = "host")]
pub use mcp_sync::{McpDoctor, McpSync, McpSyncAgent, McpSyncError};
#[cfg(feature = "ui")]
use vmux_feature::manifest::FeaturePlugin;
pub use vmux_tool::{
    CONNECTORS_URL, ConnectionSet, ConnectorAccess, ConnectorConnectionCompleted, EXTENSIONS_URL,
    McpRegistryInstalled, McpResolveOutcome, PendingMcpResolve,
};

#[vmux_feature::manifest("vmux.ron")]
pub(crate) struct Feature;

#[cfg(feature = "host")]
mod apply;
#[cfg(feature = "host")]
mod bridge;
#[cfg(feature = "host")]
mod cli;
#[cfg(feature = "host")]
mod cli_tools;
#[cfg(feature = "host")]
mod command_bar;
#[cfg(feature = "host")]
mod connection;
#[cfg(feature = "host")]
mod connector_remote;
#[cfg(feature = "host")]
mod connector_tools;
#[cfg(feature = "ui")]
mod connectors;
#[cfg(feature = "host")]
pub mod disclosure;
#[cfg(feature = "host")]
mod dotfile_inventory;
#[cfg(feature = "host")]
mod dotfile_ops;
#[cfg(feature = "host")]
mod dotfile_staging;
mod dotfiles;
#[cfg(feature = "ui")]
mod extension;
#[cfg(feature = "host")]
mod host;
mod mcp;
#[cfg(feature = "host")]
pub mod mcp_config;
#[cfg(feature = "host")]
pub mod mcp_gateway;
#[cfg(feature = "host")]
mod mcp_inventory;
#[cfg(feature = "host")]
pub mod mcp_oauth;
#[cfg(feature = "host")]
mod mcp_oauth_storage;
#[cfg(feature = "host")]
pub mod mcp_proxy;
#[cfg(feature = "host")]
pub mod mcp_registry;
#[cfg(feature = "host")]
pub mod mcp_sync;
#[cfg(feature = "host")]
mod oauth;
#[cfg(feature = "host")]
mod oauth_callback;
#[cfg(feature = "host")]
mod open;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod presentation;
#[cfg(feature = "host")]
pub mod protocol;
#[cfg(feature = "host")]
mod proxy;
#[cfg(feature = "host")]
mod request;
#[cfg(feature = "ui")]
mod route;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "ui")]
mod ui;

#[cfg(feature = "ui")]
#[vmux_page::page]
pub struct McpToolsPlugin;

#[cfg(feature = "ui")]
impl Plugin for McpToolsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(vmux_tool::Feature::MANIFEST),
            FeaturePlugin::new(Feature::MANIFEST),
            ui::ToolsPage::plugin(),
        ));

        #[cfg(feature = "host")]
        app.add_plugins(
            vmux_ecs::page::PageManifestPlugin::new(Self::manifest()).hosted(
                vmux_ecs::page::HostedPage::subtree(Self::url(), ui::ToolsPage::page().title),
            ),
        );

        app.add_plugins((
            vmux_tool::ToolRuntimePlugin,
            vmux_tool::NpmToolPlugin,
            vmux_tool::HomebrewToolPlugin,
            mcp::McpToolPlugin,
            dotfiles::DotfileToolPlugin,
        ));
        #[cfg(feature = "host")]
        app.add_plugins((
            apply::ApplyPlugin,
            McpRegistryPlugin,
            command_bar::CommandBarPlugin,
            host::ToolHostPlugin,
            ConnectorToolPlugin,
        ));
    }
}
