#![allow(clippy::type_complexity)]
#![cfg_attr(not(feature = "host"), allow(dead_code))]

use std::path::PathBuf;

use bevy_ecs::prelude::{Component, Event, Resource, SystemSet};
pub use cli_bridge::{
    CliEnvAnchor, CliRenderedOutput, CliResponder, CliToolCompleted, CliToolRequest, CliToolSet,
    CompletedCliTool,
};
pub use execution::{
    AsyncToolExecution, ToolCommandOutput, ToolExecutionContext, ToolExecutionFuture, ToolExecutor,
};
#[cfg(feature = "host")]
pub use homebrew::*;
#[cfg(feature = "host")]
pub use manifest::*;
#[cfg(feature = "host")]
pub use npm::*;
#[cfg(feature = "host")]
pub use package::{Published as ToolPackagePublished, ToolPackageDrain};
pub use provider::*;
#[cfg(feature = "host")]
pub use query::*;
pub use registry::*;
#[cfg(feature = "host")]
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

#[vmux_feature::manifest("vmux.ron")]
pub struct Feature;

#[cfg(feature = "host")]
pub mod catalog;
mod cli_bridge;
mod execution;
#[cfg(feature = "host")]
mod homebrew;
#[cfg(feature = "host")]
mod homebrew_inventory;
#[cfg(feature = "host")]
pub mod io;
#[cfg(feature = "host")]
mod manifest;
#[cfg(feature = "host")]
mod npm;
#[cfg(feature = "host")]
mod npm_inventory;
#[cfg(feature = "host")]
pub mod observation;
#[cfg(feature = "host")]
mod package;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod process;
mod provider;
#[cfg(feature = "host")]
mod query;
mod registry;
#[cfg(feature = "host")]
mod runtime;
pub mod state;
#[cfg(feature = "host")]
pub mod storage;
#[cfg(all(test, feature = "host"))]
mod tests;
#[cfg(feature = "host")]
pub mod tool_inventory;
#[allow(dead_code)]
mod win32_spec;
