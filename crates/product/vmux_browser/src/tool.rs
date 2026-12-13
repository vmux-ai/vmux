use bevy_app::prelude::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{Added, Commands, Component, Entity, IntoScheduleConfigs, Name, Query};
use serde::Deserialize;
use vmux_api::protocol::AgentRequest;
use vmux_ecs::ProcessAnchor;
use vmux_feature::manifest::FeaturePlugin;

use vmux_tool::{AddedTool, ToolCommand, ToolDispatchSet, ToolQuery};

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
pub(crate) struct AgentBrowserScroll {
    pub pane: Option<String>,
    pub to: Option<String>,
    pub delta: Option<i32>,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserClick {
    pub pane: Option<String>,
    pub reference: u32,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserFill {
    pub pane: Option<String>,
    pub reference: u32,
    pub value: String,
    pub submit: bool,
    pub anchor: Option<vmux_ecs::ProcessId>,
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
                    snapshot,
                    read_page,
                    scroll,
                    click,
                    fill,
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
    pane: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserGoBackTool {
    pane: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserGoForwardTool {
    pane: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserHistorySearchTool {
    query: String,
    limit: Option<u32>,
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

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ScrollTarget {
    Top,
    Bottom,
}

impl ScrollTarget {
    fn as_str(self) -> &'static str {
        match self {
            ScrollTarget::Top => "top",
            ScrollTarget::Bottom => "bottom",
        }
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserScrollTool {
    to: Option<ScrollTarget>,
    delta: Option<i32>,
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserClickTool {
    #[serde(rename = "ref")]
    reference: u32,
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserFillTool {
    #[serde(rename = "ref")]
    reference: u32,
    value: String,
    #[serde(default)]
    submit: bool,
    target: Option<String>,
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
                pane: args.pane.clone(),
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
                pane: args.pane.clone(),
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
                pane: args.pane.clone(),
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

fn snapshot(
    mut commands: Commands,
    requests: Query<
        (Entity, Option<&ProcessAnchor>, &BrowserSnapshotTool),
        Added<BrowserSnapshotTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&AgentBrowserSnapshot {
                pane: args
                    .target
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string),
                anchor: anchor.map(|anchor| anchor.0),
            })));
    }
}

fn read_page(
    mut commands: Commands,
    requests: Query<
        (Entity, Option<&ProcessAnchor>, &BrowserReadPageTool),
        Added<BrowserReadPageTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&AgentBrowserReadPage {
                pane: args
                    .target
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string),
                max_steps: args.max_steps.unwrap_or(10).clamp(1, 20),
                anchor: anchor.map(|anchor| anchor.0),
            })));
    }
}

fn scroll(
    mut commands: Commands,
    requests: Query<(Entity, Option<&ProcessAnchor>, &BrowserScrollTool), Added<BrowserScrollTool>>,
) {
    for (entity, anchor, args) in &requests {
        let query = if args.to.is_some() == args.delta.is_some() {
            Err("browser_scroll requires exactly one of `to` or `delta`".to_string())
        } else {
            AgentRequest::encode(&AgentBrowserScroll {
                pane: args
                    .target
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string),
                to: args.to.map(|target| target.as_str().to_string()),
                delta: args.delta,
                anchor: anchor.map(|anchor| anchor.0),
            })
        };
        commands.entity(entity).insert(ToolQuery(query));
    }
}

fn click(
    mut commands: Commands,
    requests: Query<(Entity, Option<&ProcessAnchor>, &BrowserClickTool), Added<BrowserClickTool>>,
) {
    for (entity, anchor, args) in &requests {
        let query = AgentRequest::encode(&AgentBrowserClick {
            pane: args
                .target
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            reference: args.reference,
            anchor: anchor.map(|anchor| anchor.0),
        });
        commands.entity(entity).insert(ToolQuery(query));
    }
}

fn fill(
    mut commands: Commands,
    requests: Query<(Entity, Option<&ProcessAnchor>, &BrowserFillTool), Added<BrowserFillTool>>,
) {
    for (entity, anchor, args) in &requests {
        let query = AgentRequest::encode(&AgentBrowserFill {
            pane: args
                .target
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            reference: args.reference,
            value: args.value.clone(),
            submit: args.submit,
            anchor: anchor.map(|anchor| anchor.0),
        });
        commands.entity(entity).insert(ToolQuery(query));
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

    #[test]
    fn browser_click_and_fill_accept_zero_based_reference() {
        let mut app = App::new();
        app.add_plugins(BrowserToolPlugin);
        let click_entity = app
            .world_mut()
            .spawn(BrowserClickTool {
                target: None,
                reference: 0,
            })
            .id();
        let fill_entity = app
            .world_mut()
            .spawn(BrowserFillTool {
                target: None,
                reference: 0,
                value: "hello".to_string(),
                submit: false,
            })
            .id();
        app.update();

        let click_query = app.world().get::<ToolQuery>(click_entity).unwrap();
        assert!(click_query.0.is_ok());
        let fill_query = app.world().get::<ToolQuery>(fill_entity).unwrap();
        assert!(fill_query.0.is_ok());
    }
}
