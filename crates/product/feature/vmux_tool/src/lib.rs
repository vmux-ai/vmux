#![allow(clippy::type_complexity)]

use bevy_app::{App, Plugin};
#[cfg(host)]
pub use cli::ToolCliPlugin;
pub use cli_bridge::{
    CliEnvAnchor, CliRenderedOutput, CliResponder, CliToolCompleted, CliToolRequest, CliToolSet,
    CompletedCliTool,
};
#[cfg(not(target_os = "ios"))]
pub use connection::{ConnectionSet, ConnectorConnectionCompleted, McpConnectionPlugin};
#[cfg(all(host, not(target_os = "ios")))]
pub use connector_tools::{ConnectorAccess, ConnectorToolPlugin};
pub use dotfiles::*;
#[cfg(host)]
pub use driver::mcp_gateway::{
    ExternalListOutcome, ExternalToolDefinition, McpGateway, McpGatewayHandle,
};
#[cfg(host)]
pub use driver::mcp_proxy;
#[cfg(host)]
pub use driver::mcp_proxy::McpProxy;
#[cfg(host)]
pub use driver::mcp_sync;
#[cfg(host)]
pub use driver::mcp_sync::{McpDoctor, McpSync, McpSyncAgent};
pub use execution::{
    AsyncToolExecution, ToolCommandOutput, ToolExecutionContext, ToolExecutionFuture,
};
pub use homebrew::*;
pub use manifest::*;
pub use mcp::*;
#[cfg(host)]
pub use mcp_config::{
    McpAuthSpec, McpConfigFile, McpConfigFileMut, McpConfigFileOps, McpConfigScope, McpDisclosure,
    McpLayerInput, McpLayerInputOps, McpResolvedServer, McpServerOverride, McpServerPatch,
    McpServerSpec, McpTrustStore, McpTrustStoreMut, McpTrustStoreOps, McpWorkspaceRoot,
};
#[cfg(host)]
pub use mcp_oauth::{McpOauthFlow, McpOauthStatus};
#[cfg(host)]
pub use mcp_registry::{
    McpApproveTrust, McpDeleteEntry, McpMutationResult, McpRegistryPlugin, McpResolveRequest,
    McpResolveResult, McpSaveEntry,
};
pub use npm::*;
#[cfg(host)]
pub use package::ToolPackageDrain;
pub use provider::*;
#[cfg(host)]
pub use query::*;
pub use registry::*;
pub(crate) use runtime::ToolTaskSet;
pub use runtime::{
    ExternalToolOperation, ToolInventoryChanged, ToolOperationCancelSet, ToolOperationFailed,
    ToolOperationFinished, ToolOperationRequest, ToolOperationRouteSet, ToolOperationSucceeded,
    ToolProviderTarget, ToolRuntimePlugin, ToolStoreOperation, ToolStoreTarget,
};
use vmux_feature::manifest::FeaturePlugin;
pub use vmux_macro::input;

#[doc(hidden)]
pub mod __private {
    pub use inventory;
}

extern crate self as vmux_tool;

pub const CONNECTORS_URL: &str = "vmux://tools/connectors";

pub const EXTENSIONS_URL: &str = "vmux://tools/extensions";

#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

#[cfg(host)]
mod apply;
#[cfg(host)]
mod catalog;
#[cfg(host)]
mod cli;
mod cli_bridge;
#[cfg(all(host, not(target_os = "ios")))]
mod command_bar;
#[cfg(not(target_os = "ios"))]
mod connection;
#[cfg(all(host, not(target_os = "ios")))]
mod connector_tools;
#[cfg(ui)]
mod connectors;
#[cfg(host)]
mod dotfile_inventory;
#[cfg(host)]
mod dotfile_ops;
#[cfg(host)]
mod dotfile_staging;
mod dotfiles;
mod driver;
mod execution;
#[cfg(ui)]
mod extension;
mod homebrew;
#[cfg(host)]
mod homebrew_inventory;
#[cfg(all(host, ui))]
mod host;
#[cfg(host)]
pub mod io;
mod manifest;
mod mcp;
#[cfg(host)]
pub mod mcp_config;
#[cfg(host)]
mod mcp_inventory;
#[cfg(host)]
pub mod mcp_oauth;
#[cfg(host)]
mod mcp_oauth_storage;
#[cfg(host)]
pub mod mcp_registry;
mod npm;
#[cfg(host)]
mod npm_inventory;
#[cfg(host)]
pub mod observation;
#[cfg(all(host, ui))]
mod open;
#[cfg(host)]
mod package;
#[cfg(all(host, ui))]
mod presentation;
mod process;
mod provider;
#[cfg(host)]
mod query;
mod registry;
#[cfg(ui)]
mod route;
mod runtime;
pub mod state;
mod storage;
#[cfg(test)]
mod tests;
#[cfg(host)]
pub(crate) mod tool_inventory;
#[cfg(ui)]
mod ui;

#[vmux_page::page]
pub struct ToolPlugin;

impl Plugin for ToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<Feature>::default());
        #[cfg(ui)]
        app.add_plugins(ui::ToolsPage::plugin());

        #[cfg(all(host, ui))]
        app.add_plugins(
            vmux_ecs::page::PageManifestOps(&Self::manifest())
                .plugin()
                .hosted(vmux_ecs::page::HostedPage::subtree(
                    Self::url(),
                    ui::ToolsPage::page().title,
                )),
        );

        app.add_plugins((
            ToolRuntimePlugin,
            npm::NpmToolPlugin,
            homebrew::HomebrewToolPlugin,
            mcp::McpToolPlugin,
            dotfiles::DotfileToolPlugin,
        ));

        #[cfg(all(host, not(target_os = "ios")))]
        app.add_plugins(command_bar::CommandBarPlugin);

        #[cfg(all(host, ui))]
        app.add_plugins(host::ToolHostPlugin);
        #[cfg(all(host, not(target_os = "ios")))]
        app.add_plugins(ConnectorToolPlugin);
    }
}
