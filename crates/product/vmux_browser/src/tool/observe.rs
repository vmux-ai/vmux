use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{Added, Commands, Component, Entity, IntoScheduleConfigs, Populated};
use serde::Deserialize;
use vmux_api::protocol::{AgentPayload, AgentRequest};
use vmux_ecs::{ProcessAnchor, ToolCallSet};
use vmux_tool::{QueryCall, ToolInputPlugin};

pub(super) struct ObserveToolPlugin;

impl Plugin for ObserveToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ToolInputPlugin::<BrowserSnapshotTool>::default(),
            ToolInputPlugin::<BrowserReadPageTool>::default(),
            ToolInputPlugin::<BrowserWaitForTool>::default(),
            ToolInputPlugin::<BrowserConsoleMessagesTool>::default(),
            ToolInputPlugin::<BrowserNetworkRequestsTool>::default(),
            ToolInputPlugin::<BrowserEvaluateTool>::default(),
        ))
        .add_systems(
            Update,
            (
                snapshot,
                read_page,
                wait_for,
                console_messages,
                network_requests,
                evaluate,
            )
                .in_set(ToolCallSet::Dispatch),
        );
    }
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserSnapshot {
    pub pane: Option<String>,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserReadPage {
    pub pane: Option<String>,
    pub max_steps: u8,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserWaitFor {
    pub pane: Option<String>,
    pub text: Option<String>,
    pub timeout_ms: u32,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserConsoleMessages {
    pub pane: Option<String>,
    pub level: Option<String>,
    pub clear: bool,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserNetworkRequests {
    pub pane: Option<String>,
    pub resource_type: Option<String>,
    pub failed_only: bool,
    pub clear: bool,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserEvaluate {
    pub pane: Option<String>,
    pub expression: String,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserSnapshotTool {
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserReadPageTool {
    target: Option<String>,
    max_steps: Option<u8>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserWaitForTool {
    text: Option<String>,
    timeout_ms: Option<u32>,
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserConsoleMessagesTool {
    level: Option<String>,
    #[serde(default)]
    clear: bool,
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserNetworkRequestsTool {
    resource_type: Option<String>,
    #[serde(default)]
    failed_only: bool,
    #[serde(default)]
    clear: bool,
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserEvaluateTool {
    expression: String,
    target: Option<String>,
}

fn snapshot(
    mut commands: Commands,
    requests: Populated<
        (Entity, Option<&ProcessAnchor>, &BrowserSnapshotTool),
        Added<BrowserSnapshotTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        commands
            .entity(entity)
            .insert(QueryCall(AgentRequest::try_from(AgentPayload(
                &AgentBrowserSnapshot {
                    pane: args
                        .target
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string),
                    anchor: anchor.map(|anchor| anchor.0),
                },
            ))));
    }
}

fn read_page(
    mut commands: Commands,
    requests: Populated<
        (Entity, Option<&ProcessAnchor>, &BrowserReadPageTool),
        Added<BrowserReadPageTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        commands
            .entity(entity)
            .insert(QueryCall(AgentRequest::try_from(AgentPayload(
                &AgentBrowserReadPage {
                    pane: args
                        .target
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string),
                    max_steps: args.max_steps.unwrap_or(10).clamp(1, 20),
                    anchor: anchor.map(|anchor| anchor.0),
                },
            ))));
    }
}

fn wait_for(
    mut commands: Commands,
    requests: Populated<
        (Entity, Option<&ProcessAnchor>, &BrowserWaitForTool),
        Added<BrowserWaitForTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        let query = AgentRequest::try_from(AgentPayload(&AgentBrowserWaitFor {
            pane: args
                .target
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            text: args
                .text
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            timeout_ms: args.timeout_ms.unwrap_or(5_000).clamp(100, 30_000),
            anchor: anchor.map(|anchor| anchor.0),
        }));
        commands.entity(entity).insert(QueryCall(query));
    }
}

fn console_messages(
    mut commands: Commands,
    requests: Populated<
        (Entity, Option<&ProcessAnchor>, &BrowserConsoleMessagesTool),
        Added<BrowserConsoleMessagesTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        let query = AgentRequest::try_from(AgentPayload(&AgentBrowserConsoleMessages {
            pane: args
                .target
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            level: args
                .level
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            clear: args.clear,
            anchor: anchor.map(|anchor| anchor.0),
        }));
        commands.entity(entity).insert(QueryCall(query));
    }
}

fn network_requests(
    mut commands: Commands,
    requests: Populated<
        (Entity, Option<&ProcessAnchor>, &BrowserNetworkRequestsTool),
        Added<BrowserNetworkRequestsTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        let query = AgentRequest::try_from(AgentPayload(&AgentBrowserNetworkRequests {
            pane: args
                .target
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            resource_type: args
                .resource_type
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            failed_only: args.failed_only,
            clear: args.clear,
            anchor: anchor.map(|anchor| anchor.0),
        }));
        commands.entity(entity).insert(QueryCall(query));
    }
}

fn evaluate(
    mut commands: Commands,
    requests: Populated<
        (Entity, Option<&ProcessAnchor>, &BrowserEvaluateTool),
        Added<BrowserEvaluateTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        let trimmed = args.expression.trim();
        let query = if trimmed.is_empty() {
            Err("browser_evaluate.expression is empty".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentBrowserEvaluate {
                pane: args
                    .target
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string),
                expression: trimmed.to_string(),
                anchor: anchor.map(|anchor| anchor.0),
            }))
        };
        commands.entity(entity).insert(QueryCall(query));
    }
}
