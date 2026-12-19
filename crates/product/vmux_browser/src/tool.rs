use bevy_app::prelude::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{Commands, Component, Entity, IntoScheduleConfigs, Name, Query};
use serde::Deserialize;
use vmux_api::protocol::AgentRequest;
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{AddedTool, ToolCommand, ToolDispatchSet};

#[cfg(feature = "host")]
pub(crate) use interact::{
    AgentBrowserClick, AgentBrowserFill, AgentBrowserHover, AgentBrowserPressKey,
    AgentBrowserScroll, AgentBrowserSelect,
};
#[cfg(feature = "host")]
pub(crate) use observe::{
    AgentBrowserConsoleMessages, AgentBrowserReadPage, AgentBrowserSnapshot, AgentBrowserWaitFor,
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

pub struct BrowserToolPlugin;

impl Plugin for BrowserToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .add_systems(Startup, register_agent_policy)
            .add_systems(
                Update,
                (
                    navigate,
                    go_back,
                    go_forward,
                    history_search,
                    observe::snapshot,
                    observe::read_page,
                    observe::wait_for,
                    observe::console_messages,
                    interact::scroll,
                    interact::click,
                    interact::fill,
                    interact::press_key,
                    interact::hover,
                    interact::select,
                )
                    .in_set(ToolDispatchSet),
            );
    }
}

fn register_agent_policy(mut commands: Commands) {
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("/"));
    let codex_home = std::env::var_os("CODEX_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    commands.spawn((
        Name::new("Browser agent policy"),
        vmux_ecs::agent::AgentPromptContribution(
            "Use the available vmux browser tools and layout tools to navigate web URLs and any registered vmux:// page (browser, terminal, git, knowledge, containers, simulator, workflows, settings, debug, ui, etc.), and discover specialized page tools gradually via vmux_list_tools / vmux_describe_tools / vmux_call_tool as needed. Do not look for a built-in web search or connector discovery. For website visuals, use code-native design or available project assets when no image tool is available."
                .to_string(),
        ),
        vmux_ecs::agent::AgentDisabledSkillRoot(
            codex_home.join("plugins/cache/openai-bundled/browser"),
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
    requests: Query<(Entity, &BrowserNavigateTool), AddedTool<BrowserNavigateTool>>,
) {
    for (entity, args) in &requests {
        let trimmed = args.url.trim();
        let command = if trimmed.is_empty() {
            Err("browser_navigate.url is empty".to_string())
        } else if !NavigationUrlPolicy(trimmed).is_allowed() {
            Err("browser_navigate.url scheme is not allowed".to_string())
        } else {
            AgentRequest::encode(&AgentBrowserNavigate {
                url: args.url.clone(),
                pane: args
                    .target
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string),
            })
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn go_back(
    mut commands: Commands,
    requests: Query<(Entity, &BrowserGoBackTool), AddedTool<BrowserGoBackTool>>,
) {
    for (entity, args) in &requests {
        commands
            .entity(entity)
            .insert(ToolCommand(AgentRequest::encode(&AgentBrowserGoBack {
                pane: args
                    .target
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string),
            })));
    }
}

fn go_forward(
    mut commands: Commands,
    requests: Query<(Entity, &BrowserGoForwardTool), AddedTool<BrowserGoForwardTool>>,
) {
    for (entity, args) in &requests {
        commands
            .entity(entity)
            .insert(ToolCommand(AgentRequest::encode(&AgentBrowserGoForward {
                pane: args
                    .target
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string),
            })));
    }
}

fn history_search(
    mut commands: Commands,
    requests: Query<(Entity, &BrowserHistorySearchTool), AddedTool<BrowserHistorySearchTool>>,
) {
    for (entity, args) in &requests {
        let command = if args.query.trim().is_empty() {
            Err("browser_history_search.query is empty".to_string())
        } else {
            AgentRequest::encode(&AgentBrowserHistorySearch {
                query: args.query.clone(),
                limit: args.limit.unwrap_or(20).min(100),
            })
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_registers_its_agent_policy() {
        let mut app = App::new();
        app.add_plugins(BrowserToolPlugin);
        app.update();

        let mut policies = app.world_mut().query::<(
            &vmux_ecs::agent::AgentPromptContribution,
            &vmux_ecs::agent::AgentDisabledSkillRoot,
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
        let decoded = encoded
            .decode::<AgentBrowserNavigate>()
            .unwrap()
            .expect("decoded navigate");
        assert_eq!(decoded.url, "vmux://projects/");
        assert_eq!(decoded.pane.as_deref(), Some("pane:9"));
        assert!(
            app.world()
                .get::<vmux_tool::ToolDispatchError>(legacy_pane)
                .is_some()
        );
    }
}
