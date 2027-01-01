use std::path::PathBuf;

use bevy_ecs::prelude::{Component, Event, Resource, SystemSet};
pub use cli_bridge::{
    CliEnvAnchor, CliFail, CliPrepareError, CliPreparedCall, CliRenderedOutput, CliToolCall,
    CliToolCompleted, CliToolSet, CliToolSpawn, CompletedCliTool,
};
pub use execution::{AsyncToolExecution, CommandOutput, ExecutionContext, ToolExecutionFuture};
#[cfg(feature = "host")]
pub use homebrew::{BrewfileImport, HomebrewToolPlugin, ImportBrewfile, ImportedBrewfile};
pub use input::ToolInputPlugin;
#[cfg(feature = "host")]
pub(crate) use manifest::BrewPackageNames;
#[cfg(all(feature = "host", any(not(target_os = "ios"), test)))]
pub use manifest::{BoundStoreWaker, LeaseAcquire};
#[cfg(feature = "host")]
pub use manifest::{
    DotfilesManifest, Lease, ManifestWrite, Store, StoreExecution, StorePaths, ToolsManifest,
    ToolsManifestError,
};
#[cfg(feature = "host")]
pub use npm::{
    ImportNpmManifest, ImportedNpmManifest, NpmManifest, NpmManifestError, NpmProvider,
    NpmToolPlugin,
};
#[cfg(feature = "host")]
pub use package::{PackageRequester, Published as ToolPackagePublished};
pub use provider::{ProviderBinding, ProviderId};
#[cfg(feature = "host")]
pub use query::{
    AgentWorkingDirectory, QueryHandled, QueryMessage, QueryRequest, ToolQueryRouteSet,
    ToolQueryRuntimePlugin,
};
#[cfg(feature = "host")]
pub use query_plugin::ToolQueryPlugin;
pub use registry::{
    AcpSessionContext, AcpTerminalContext, AddedTool, Call, Catalog, CatalogQuery, CommandCall,
    CommandFallback, Definition, DispatchFlush, Input, InputRegistration, Invocation, QueryCall,
    ToolDispatchError, ToolDispatchSet, ToolRegistryError, ToolRegistryPlugin, ToolRequestSet,
    ToolResolveSet, UnclaimedToolInvocation,
};
#[cfg(feature = "host")]
pub use runtime::{
    ExternalToolOperation, InventoryChanged, OperationFailed, OperationFinished, OperationSpec,
    OperationSucceeded, StoreOperation, ToolOperationCancelSet, ToolOperationRouteSet,
    ToolProviderTarget, ToolRuntimePlugin, ToolStoreTarget, ToolTaskSet,
};
use vmux_api::mcp::McpServerResult;
use vmux_api::protocol::ManagedMcpServer;
pub use vmux_macro::input;

extern crate self as vmux_tool;

pub const CONNECTORS_ROUTE: &str = "connectors";

pub const EXTENSIONS_ROUTE: &str = "extensions";

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConnectionSet;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ConnectorAccess(pub Vec<String>);

#[derive(Event)]
pub struct ConnectorConnectionCompleted(pub McpServerResult);

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct McpRegistryInstalled;

#[derive(Component, Clone, Debug)]
pub struct PendingMcpResolve {
    pub config_dir: PathBuf,
    pub profile_dir: PathBuf,
    pub cwd: Option<PathBuf>,
    pub agent_id: Option<String>,
    pub env: Vec<(String, String)>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct McpResolveOutcome {
    pub managed: Vec<ManagedMcpServer>,
    pub diagnostics: Vec<String>,
    pub repo_root: Option<String>,
}

#[vmux_manifest::manifest("vmux.ron")]
pub struct Feature;

#[cfg(feature = "host")]
pub mod catalog;
mod cli_bridge;
mod execution;
#[cfg(feature = "host")]
mod homebrew;
#[cfg(feature = "host")]
mod homebrew_inventory;
mod input;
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
#[cfg(feature = "host")]
mod query_plugin;
mod registry;
mod requests;
#[cfg(feature = "host")]
mod runtime;
pub mod state;
#[cfg(feature = "host")]
pub mod storage;
#[cfg(all(test, feature = "host"))]
mod tests;
#[cfg(feature = "host")]
pub mod tool_inventory;
