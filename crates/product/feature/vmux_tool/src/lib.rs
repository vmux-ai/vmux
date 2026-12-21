#![allow(clippy::type_complexity)]

use std::path::PathBuf;

use bevy_ecs::prelude::{Component, Event, Resource, SystemSet};
pub use cli_bridge::{
    CliEnvAnchor, CliRenderedOutput, CliResponder, CliToolCompleted, CliToolRequest, CliToolSet,
    CompletedCliTool,
};
pub use execution::{
    AsyncToolExecution, ToolCommandOutput, ToolExecutionContext, ToolExecutionFuture,
};
pub use homebrew::*;
pub use manifest::*;
pub use npm::*;
#[cfg(host)]
pub use package::{Published as ToolPackagePublished, ToolPackageDrain};
pub use provider::*;
#[cfg(host)]
pub use query::*;
pub use registry::*;
pub use runtime::{
    ExternalToolOperation, ToolInventoryChanged, ToolOperationCancelSet, ToolOperationFailed,
    ToolOperationFinished, ToolOperationRequest, ToolOperationRouteSet, ToolOperationSucceeded,
    ToolProviderTarget, ToolRuntimePlugin, ToolStoreOperation, ToolStoreTarget, ToolTaskSet,
};
pub use vmux_macro::input;

#[doc(hidden)]
pub mod __private {
    pub use inventory;
}

extern crate self as vmux_tool;

pub const CONNECTORS_URL: &str = "vmux://tools/connectors";

pub const EXTENSIONS_URL: &str = "vmux://tools/extensions";

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConnectionSet;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ConnectorAccess(pub Vec<String>);

#[derive(Event)]
pub struct ConnectorConnectionCompleted(pub vmux_api::mcp::McpServerResult);

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct McpRegistryInstalled;

#[derive(Component, Clone, Debug)]
pub struct McpResolveRequest {
    pub config_dir: PathBuf,
    pub profile_dir: PathBuf,
    pub cwd: Option<PathBuf>,
    pub agent_id: Option<String>,
    pub env: Vec<(String, String)>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct McpResolveResult {
    pub managed: Vec<vmux_api::protocol::ManagedMcpServer>,
    pub diagnostics: Vec<String>,
    pub repo_root: Option<String>,
}

#[vmux_feature::manifest("feature.ron")]
pub struct Feature;

#[cfg(host)]
pub mod catalog;
mod cli_bridge;
mod driver;
mod execution;
mod homebrew;
#[cfg(host)]
mod homebrew_inventory;
#[cfg(host)]
pub mod io;
mod manifest;
mod npm;
#[cfg(host)]
mod npm_inventory;
#[cfg(host)]
pub mod observation;
#[cfg(host)]
mod package;
mod process;
mod provider;
#[cfg(host)]
mod query;
mod registry;
mod runtime;
pub mod state;
pub mod storage;
#[cfg(test)]
mod tests;
#[cfg(host)]
pub mod tool_inventory;
