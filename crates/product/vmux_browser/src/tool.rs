use bevy_app::prelude::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{
    Added, Commands, Component, Entity, IntoScheduleConfigs, Name, Populated, Res, Resource,
};
use serde::Deserialize;
use vmux_api::browser::AgentOpenBrowser;
use vmux_api::protocol::{AgentPayload, AgentRequest, ProcessId};
use vmux_ecs::cli::{CliInvocation, CliOutcome, CliToolSet};
use vmux_ecs::{ProcessAnchor, ToolCallSet};
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{
    AddedTool, CliRenderedOutput, CliToolCall, CompletedCliTool, ToolCommand, ToolInputPlugin,
};

use crate::cli_commands::BrowserOpen;

#[cfg(feature = "host")]
pub(crate) use interact::{
    AgentBrowserClick, AgentBrowserFill, AgentBrowserHover, AgentBrowserPressKey,
    AgentBrowserScroll, AgentBrowserSelect,
};
#[cfg(feature = "host")]
pub(crate) use observe::{
    AgentBrowserConsoleMessages, AgentBrowserEvaluate, AgentBrowserNetworkRequests,
    AgentBrowserReadPage, AgentBrowserSnapshot, AgentBrowserWaitFor,
};

mod interact;
mod observe;

#[vmux_api::agent]
pub(crate) struct AgentBrowserNavigate {
    pub url: String,
    pub pane: Option<String>,
}

#[vmux_api::agent]
pub(crate) struct AgentBrowserGoBack {
    pub pane: Option<String>,
}

#[vmux_api::agent]
pub(crate) struct AgentBrowserGoForward {
    pub pane: Option<String>,
}

#[vmux_api::agent]
pub(crate) struct AgentBrowserHistorySearch {
    pub query: String,
    pub limit: u32,
}

pub(crate) struct NavigationUrlPolicy<'a>(pub(crate) &'a str);

impl NavigationUrlPolicy<'_> {
    pub(crate) fn is_allowed(&self) -> bool {
        let trimmed = self.0.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return false;
        }
        if trimmed.eq_ignore_ascii_case("about:blank") {
            return true;
        }
        let Ok(parsed) = url::Url::parse(trimmed) else {
            return false;
        };
        matches!(parsed.scheme(), "http" | "https" | "file" | "vmux" | "git")
    }
}

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct BrowserToolEnvConfig {
    pub codex_home: std::path::PathBuf,
}

struct ProcessBrowserToolEnv;

impl From<ProcessBrowserToolEnv> for BrowserToolEnvConfig {
    fn from(_: ProcessBrowserToolEnv) -> Self {
        let mut home = None;
        let mut codex_home = None;
        for (key, value) in std::env::vars_os() {
            if key == "HOME" {
                home = Some(std::path::PathBuf::from(value));
            } else if key == "CODEX_HOME" {
                codex_home = Some(std::path::PathBuf::from(value));
            }
        }
        let home = home.unwrap_or_else(|| std::path::PathBuf::from("/"));
        let codex_home = codex_home.unwrap_or_else(|| home.join(".codex"));
        Self { codex_home }
    }
}

pub struct BrowserToolPlugin;

impl Plugin for BrowserToolPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_insert_with(|| BrowserToolEnvConfig::from(ProcessBrowserToolEnv));
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            observe::ObserveToolPlugin,
            interact::InteractToolPlugin,
            ToolInputPlugin::<BrowserNavigateTool>::default(),
            ToolInputPlugin::<BrowserGoBackTool>::default(),
            ToolInputPlugin::<BrowserGoForwardTool>::default(),
            ToolInputPlugin::<BrowserHistorySearchTool>::default(),
        ))
        .add_systems(Startup, register_agent_policy)
        .add_systems(
            Update,
            (navigate, go_back, go_forward, history_search).in_set(ToolCallSet::Dispatch),
        )
        .add_systems(Update, route_open.in_set(CliToolSet::Route))
        .add_systems(Update, format_open.in_set(CliToolSet::Format));
    }
}

fn register_agent_policy(env: Res<BrowserToolEnvConfig>, mut commands: Commands) {
    commands.spawn((
        Name::new("Browser agent policy"),
        vmux_contract::agent::AgentPromptContribution(
            "Use the available vmux browser tools and layout tools to navigate web URLs and any registered vmux:// page (browser, terminal, git, knowledge, containers, simulator, workflows, settings, debug, ui, etc.), and discover specialized page tools gradually via vmux_list_tools / vmux_describe_tools / vmux_call_tool as needed. Do not look for a built-in web search or connector discovery. For website visuals, use code-native design or available project assets when no image tool is available."
                .to_string(),
        ),
        vmux_contract::agent::AgentDisabledSkillRoot(
            env.codex_home.join("plugins/cache/openai-bundled/browser"),
        ),
    ));
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserNavigateTool {
    url: String,
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserGoBackTool {
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserGoForwardTool {
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserHistorySearchTool {
    query: String,
    limit: Option<u32>,
}

fn navigate(
    mut commands: Commands,
    requests: Populated<(Entity, &BrowserNavigateTool), AddedTool<BrowserNavigateTool>>,
) {
    for (entity, args) in &requests {
        let trimmed = args.url.trim();
        let command = if trimmed.is_empty() {
            Err("browser_navigate.url is empty".to_string())
        } else if !NavigationUrlPolicy(trimmed).is_allowed() {
            Err("browser_navigate.url scheme is not allowed".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentBrowserNavigate {
                url: args.url.clone(),
                pane: args
                    .target
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string),
            }))
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn go_back(
    mut commands: Commands,
    requests: Populated<(Entity, &BrowserGoBackTool), AddedTool<BrowserGoBackTool>>,
) {
    for (entity, args) in &requests {
        commands
            .entity(entity)
            .insert(ToolCommand(AgentRequest::try_from(AgentPayload(
                &AgentBrowserGoBack {
                    pane: args
                        .target
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string),
                },
            ))));
    }
}

fn go_forward(
    mut commands: Commands,
    requests: Populated<(Entity, &BrowserGoForwardTool), AddedTool<BrowserGoForwardTool>>,
) {
    for (entity, args) in &requests {
        commands
            .entity(entity)
            .insert(ToolCommand(AgentRequest::try_from(AgentPayload(
                &AgentBrowserGoForward {
                    pane: args
                        .target
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string),
                },
            ))));
    }
}

fn history_search(
    mut commands: Commands,
    requests: Populated<(Entity, &BrowserHistorySearchTool), AddedTool<BrowserHistorySearchTool>>,
) {
    for (entity, args) in &requests {
        let command = if args.query.trim().is_empty() {
            Err("browser_history_search.query is empty".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentBrowserHistorySearch {
                query: args.query.clone(),
                limit: args.limit.unwrap_or(20).min(100),
            }))
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn route_open(
    invocations: Populated<(Entity, &CliInvocation, &BrowserOpen), Added<BrowserOpen>>,
    mut commands: Commands,
) {
    for (entity, invocation, command) in &invocations {
        let anchor = match vmux_ecs::cli::CliArgValue::from((invocation, "anchor"))
            .0
            .map(str::parse::<ProcessId>)
            .transpose()
        {
            Ok(anchor) => anchor,
            Err(error) => {
                commands.entity(entity).insert(CliOutcome(Err(format!(
                    "invalid browser launch anchor: {error}"
                ))));
                continue;
            }
        };
        if anchor.is_some() && command.source.is_none() {
            commands.entity(entity).insert(CliOutcome(Err(
                "browser launch anchor requires a source conversation".into(),
            )));
            continue;
        }
        let url = match vmux_api::browser::Url::parse(&command.url) {
            Ok(url) => url,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        let mut request = commands.spawn((
            CliToolCall {
                invocation: entity,
                command: invocation.command.clone(),
                json: false,
                profile: None,
                out_path: None,
            },
            ToolCommand(AgentRequest::try_from(AgentPayload(&AgentOpenBrowser {
                url: url.as_str().to_string(),
                source: command.source.clone(),
            }))),
        ));
        if let Some(anchor) = anchor {
            request.insert(ProcessAnchor(anchor));
        }
    }
}

fn format_open(
    requests: Populated<(Entity, &CliToolCall), CompletedCliTool>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        if request.command != "browser.open" {
            continue;
        }
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(String::new())));
    }
}

#[cfg(test)]
mod tests {
    use vmux_tool::CliToolCompleted;

    use super::*;

    #[test]
    fn browser_registers_its_agent_policy() {
        let mut app = App::new();
        app.add_plugins(BrowserToolPlugin);
        app.update();

        let mut policies = app.world_mut().query::<(
            &vmux_contract::agent::AgentPromptContribution,
            &vmux_contract::agent::AgentDisabledSkillRoot,
        )>();
        let policies = policies.iter(app.world()).collect::<Vec<_>>();
        assert_eq!(policies.len(), 1);
        assert!(policies[0].0.0.contains("vmux browser tools"));
        assert!(policies[0].0.0.contains("vmux://"));
        assert!(policies[0].0.0.contains("vmux_list_tools"));
        assert!(
            policies[0]
                .1
                .0
                .ends_with("plugins/cache/openai-bundled/browser")
        );
    }

    #[cfg(feature = "host")]
    #[test]
    fn browser_navigate_uses_target_parameter() {
        let mut app = App::new();
        app.add_plugins((vmux_tool::ToolRegistryPlugin, BrowserToolPlugin));
        let nav = app
            .world_mut()
            .spawn((
                Name::new("browser_navigate"),
                vmux_ecs::JsonArguments(serde_json::json!({
                    "url": "vmux://projects/",
                    "target": "pane:9"
                })),
                vmux_tool::ToolInvocation,
            ))
            .id();
        let legacy_pane = app
            .world_mut()
            .spawn((
                Name::new("browser_navigate"),
                vmux_ecs::JsonArguments(serde_json::json!({
                    "url": "vmux://projects/",
                    "pane": "pane:9"
                })),
                vmux_tool::ToolInvocation,
            ))
            .id();
        app.update();

        let command = app.world().get::<ToolCommand>(nav).unwrap();
        let encoded = command.0.as_ref().unwrap();
        let decoded = AgentPayload::<Option<AgentBrowserNavigate>>::try_from(encoded)
            .unwrap()
            .0
            .expect("decoded navigate");
        assert_eq!(decoded.url, "vmux://projects/");
        assert_eq!(decoded.pane.as_deref(), Some("pane:9"));
        assert!(
            app.world()
                .get::<vmux_tool::ToolDispatchError>(legacy_pane)
                .is_some()
        );
    }

    #[test]
    fn browser_open_cli_routes_to_agent_open_browser_and_enforces_anchor_source() {
        let mut app = App::new();
        app.add_plugins(BrowserToolPlugin);
        let anchor = ProcessId::new();
        let url = "https://example.test/auth?state=%2B%2F&challenge=a+b";
        let inv = app
            .world_mut()
            .spawn((
                CliInvocation {
                    command: "browser.open".into(),
                    arguments: std::collections::BTreeMap::from([
                        ("url".into(), vec![url.into()]),
                        ("source".into(), vec!["setup-session".into()]),
                        ("anchor".into(), vec![anchor.to_string().into()]),
                    ]),
                },
                BrowserOpen {
                    url: url.into(),
                    source: Some("setup-session".into()),
                },
            ))
            .id();
        let missing_source = app
            .world_mut()
            .spawn((
                CliInvocation {
                    command: "browser.open".into(),
                    arguments: std::collections::BTreeMap::from([
                        ("url".into(), vec![url.into()]),
                        ("anchor".into(), vec![anchor.to_string().into()]),
                    ]),
                },
                BrowserOpen {
                    url: url.into(),
                    source: None,
                },
            ))
            .id();
        app.update();

        let mut query = app
            .world_mut()
            .query::<(&CliToolCall, &ToolCommand, Option<&ProcessAnchor>)>();
        let (request, command, routed_anchor) = query.single(app.world()).unwrap();
        assert_eq!(request.invocation, inv);
        assert_eq!(routed_anchor.map(|value| value.0), Some(anchor));
        let decoded =
            AgentPayload::<Option<AgentOpenBrowser>>::try_from(command.0.as_ref().unwrap())
                .unwrap()
                .0
                .unwrap();
        assert_eq!(decoded.url, url);
        assert_eq!(decoded.source.as_deref(), Some("setup-session"));

        let error = app
            .world()
            .get::<CliOutcome>(missing_source)
            .unwrap()
            .0
            .as_ref()
            .unwrap_err();
        assert!(error.contains("browser launch anchor requires a source conversation"));
    }

    #[test]
    fn browser_open_formatter_suppresses_ok_output() {
        let mut app = App::new();
        app.add_plugins(BrowserToolPlugin);
        let entity = app
            .world_mut()
            .spawn((
                CliToolCall {
                    invocation: Entity::PLACEHOLDER,
                    command: "browser.open".into(),
                    json: false,
                    profile: None,
                    out_path: None,
                },
                CliToolCompleted {
                    text: String::new(),
                    image: None,
                    command_ok: true,
                },
            ))
            .id();
        app.update();
        assert_eq!(
            app.world().get::<CliRenderedOutput>(entity).unwrap().0,
            Ok(String::new())
        );
    }
}
