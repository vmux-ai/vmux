use serde::{Deserialize, Serialize};
use vmux_api::JsonSchema;
use vmux_api::flag::Declaration;

use super::ManifestError;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub enum ShortcutKind {
    Direct(String),
    Chord(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Shortcut {
    pub shortcut: ShortcutKind,
    pub when: Option<String>,
    #[serde(default)]
    pub repeatable: bool,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CommandMcp {
    pub description: String,
    #[serde(default)]
    pub input_schema: Option<JsonSchema>,
    #[serde(default)]
    pub allow_agent: bool,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub id: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub label: String,
    pub group: String,
    #[serde(default)]
    pub group_message_ids: Vec<String>,
    #[serde(default)]
    pub accelerator: Option<String>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub native_menu: bool,
    #[serde(default)]
    pub shortcut_label: Option<String>,
    #[serde(default)]
    pub shortcuts: Vec<Shortcut>,
    #[serde(default)]
    pub toolbar: Option<CommandToolbar>,
    #[serde(default)]
    pub mcp: Option<CommandMcp>,
    #[serde(default)]
    pub flag: Option<String>,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CommandToolbar {
    pub icon: vmux_api::BuiltinIcon,
    #[serde(default)]
    pub rank: i32,
}

#[derive(Clone, Deserialize)]
#[serde(from = "CommandBarEntryWire")]
pub struct CommandBarEntry {
    pub id: String,
    pub title: String,
    pub title_message_id: String,
    pub subtitle: String,
    pub subtitle_message_id: String,
    pub detail: String,
    pub leading: String,
    pub trailing: String,
    pub badge: String,
    pub url: String,
    pub query_prefix: String,
    pub value: String,
    pub keywords: Vec<String>,
    pub rank: i32,
    pub close: bool,
}

#[derive(Deserialize)]
#[serde(transparent)]
struct DefaultTrue(bool);

impl Default for DefaultTrue {
    fn default() -> Self {
        Self(true)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandBarEntryWire {
    id: String,
    title: String,
    #[serde(default)]
    title_message_id: String,
    #[serde(default)]
    subtitle: String,
    #[serde(default)]
    subtitle_message_id: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    leading: String,
    #[serde(default)]
    trailing: String,
    #[serde(default)]
    badge: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    query_prefix: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    rank: i32,
    #[serde(default)]
    close: DefaultTrue,
}

impl From<CommandBarEntryWire> for CommandBarEntry {
    fn from(wire: CommandBarEntryWire) -> Self {
        Self {
            id: wire.id,
            title: wire.title,
            title_message_id: wire.title_message_id,
            subtitle: wire.subtitle,
            subtitle_message_id: wire.subtitle_message_id,
            detail: wire.detail,
            leading: wire.leading,
            trailing: wire.trailing,
            badge: wire.badge,
            url: wire.url,
            query_prefix: wire.query_prefix,
            value: wire.value,
            keywords: wire.keywords,
            rank: wire.rank,
            close: wire.close.0,
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchEngineManifest {
    pub id: String,
    pub name: String,
    pub hosts: Vec<String>,
    pub query_url: String,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolProviderManifest {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_message_id: String,
    #[serde(default)]
    pub route_title: String,
    #[serde(default)]
    pub route_title_message_id: String,
    #[serde(default)]
    pub short_label: String,
    #[serde(default)]
    pub route: String,
    #[serde(default)]
    pub rank: i32,
    #[serde(default)]
    pub thumbnails: bool,
    #[serde(default)]
    pub apply: bool,
    #[serde(default)]
    pub brewfile: bool,
}

#[derive(Clone, Copy, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ToolAvailability {
    #[default]
    Always,
    OutsideAcpSession,
    WithoutAcpTerminals,
}

impl ToolAvailability {
    pub fn allows(self, acp_session: bool, acp_terminals: bool) -> bool {
        match self {
            Self::Always => true,
            Self::OutsideAcpSession => !acp_session,
            Self::WithoutAcpTerminals => !acp_terminals,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolDisclosure {
    #[default]
    #[serde(alias = "Lazy")]
    Lazy,
    #[serde(alias = "Eager")]
    Eager,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub description: String,
    pub input_schema: JsonSchema,
    #[serde(default)]
    pub availability: ToolAvailability,
    #[serde(default)]
    pub shell_aware: bool,
    #[serde(default)]
    pub disclosure: ToolDisclosure,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub pane_action: Option<PaneToolAction>,
    #[serde(default)]
    pub flag: Option<String>,
}

pub(super) struct ValidTool;

impl TryFrom<&Tool> for ValidTool {
    type Error = ManifestError;

    fn try_from(tool: &Tool) -> Result<Self, Self::Error> {
        if let Some(group) = &tool.group
            && group.trim().is_empty()
        {
            return Err(ManifestError::InvalidTool(format!(
                "tool {} has empty group",
                tool.name
            )));
        }
        if let Some(flag) = &tool.flag
            && !Declaration::is_valid_key(flag)
        {
            return Err(ManifestError::InvalidTool(format!(
                "invalid tool flag key {flag} for {}",
                tool.name
            )));
        }
        tool.input_schema.validate().map_err(|error| {
            ManifestError::InvalidTool(format!("invalid tool input schema: {error}"))
        })?;
        Ok(Self)
    }
}

impl Tool {
    pub fn resolved_group(&self) -> String {
        if let Some(group) = self
            .group
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            return group.to_string();
        }
        Self::default_group(&self.name)
    }

    pub fn default_group(name: &str) -> String {
        let trimmed = name.trim();
        let candidate = trimmed.split('_').next().unwrap_or(trimmed);
        if candidate.is_empty() {
            "general".to_string()
        } else {
            candidate.to_string()
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpServer {
    #[serde(default)]
    pub setup_url: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub client_id_env: Option<String>,
    #[serde(default)]
    pub account_endpoint: Option<String>,
    pub id: String,
    pub name: String,
    pub url: String,
    pub scopes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub enum PaneContext {
    Any,
    Web,
    Editor,
    Git,
    Terminal,
    Knowledge,
    Containers,
    Sessions,
    Simulator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneContextMatch(pub bool);

impl From<(PaneContext, &str)> for PaneContextMatch {
    fn from((context, url): (PaneContext, &str)) -> Self {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return Self(false);
        }
        let matched = match context {
            PaneContext::Any => true,
            PaneContext::Web => trimmed.starts_with("http://") || trimmed.starts_with("https://"),
            PaneContext::Editor => {
                trimmed.starts_with("file://") || trimmed.starts_with("vmux://editor/")
            }
            PaneContext::Git => {
                trimmed
                    .get(..6)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("git://"))
                    || trimmed
                        .get(..11)
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("vmux://git/"))
            }
            PaneContext::Terminal => trimmed.starts_with("vmux://terminal/"),
            PaneContext::Knowledge => trimmed.starts_with("vmux://knowledge/"),
            PaneContext::Containers => {
                trimmed.starts_with("vmux://vm/")
                    || trimmed.starts_with("vmux://docker/")
                    || trimmed.starts_with("vmux://containers/")
            }
            PaneContext::Sessions => trimmed.starts_with("vmux://sessions/"),
            PaneContext::Simulator => trimmed.starts_with("vmux://simulator/"),
        };
        Self(matched)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaneToolAction {
    pub title: String,
    #[serde(default)]
    pub title_message_id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub description_message_id: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub contexts: Vec<PaneContext>,
    #[serde(default)]
    pub url_patterns: Vec<String>,
    #[serde(default)]
    pub optional_tools: Vec<String>,
    #[serde(default)]
    pub execution: WorkflowExecution,
    #[serde(default)]
    pub prompt: String,
}

impl PaneToolAction {
    pub fn matches_url(&self, url: &str) -> bool {
        if self
            .contexts
            .iter()
            .any(|context| PaneContextMatch::from((*context, url)).0)
        {
            return true;
        }
        self.url_patterns.iter().any(|pattern| {
            let pattern = pattern.trim();
            if pattern.is_empty() {
                return false;
            }
            if let Some(prefix) = pattern.strip_suffix('*') {
                url.starts_with(prefix)
            } else {
                url == pattern || url.starts_with(pattern)
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub enum WorkflowSurface {
    BrowserToolbar,
    PaneAgentMenu,
    SlashCommand,
    CommandBar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum WorkflowExecution {
    #[default]
    BackgroundOneShot,
    ForegroundSession,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentWorkflow {
    pub id: String,
    pub slash: String,
    pub title: String,
    #[serde(default)]
    pub title_message_id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub description_message_id: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub surfaces: Vec<WorkflowSurface>,
    #[serde(default)]
    pub contexts: Vec<PaneContext>,
    #[serde(default)]
    pub url_patterns: Vec<String>,
    #[serde(default)]
    pub default_tools: Vec<String>,
    #[serde(default)]
    pub optional_tools: Vec<String>,
    #[serde(default)]
    pub execution: WorkflowExecution,
    pub prompt: String,
}

pub(super) struct ValidAgentWorkflow;

impl TryFrom<&AgentWorkflow> for ValidAgentWorkflow {
    type Error = ManifestError;

    fn try_from(workflow: &AgentWorkflow) -> Result<Self, Self::Error> {
        if workflow.id.trim().is_empty() {
            return Err(ManifestError::InvalidWorkflow(
                "workflow requires an id".into(),
            ));
        }
        let slash = workflow.slash.trim();
        if slash.is_empty() || slash.chars().any(char::is_whitespace) || slash.starts_with('/') {
            return Err(ManifestError::InvalidWorkflow(format!(
                "workflow {} has invalid slash name",
                workflow.id
            )));
        }
        if workflow.title.trim().is_empty() {
            return Err(ManifestError::InvalidWorkflow(format!(
                "workflow {} requires a title",
                workflow.id
            )));
        }
        if workflow.prompt.trim().is_empty() {
            return Err(ManifestError::InvalidWorkflow(format!(
                "workflow {} requires a prompt",
                workflow.id
            )));
        }
        for tool in workflow
            .default_tools
            .iter()
            .chain(workflow.optional_tools.iter())
        {
            if tool.trim().is_empty() {
                return Err(ManifestError::InvalidWorkflow(format!(
                    "workflow {} has empty tool name",
                    workflow.id
                )));
            }
        }
        Ok(Self)
    }
}

impl AgentWorkflow {
    pub fn has_surface(&self, surface: WorkflowSurface) -> bool {
        self.surfaces.contains(&surface)
    }

    pub fn exposed_in_pane_menu(&self) -> bool {
        self.has_surface(WorkflowSurface::PaneAgentMenu)
            || self.has_surface(WorkflowSurface::BrowserToolbar)
    }

    pub fn matches_url(&self, url: &str) -> bool {
        if self.contexts.is_empty() && self.url_patterns.is_empty() {
            return PaneContextMatch::from((PaneContext::Web, url)).0;
        }
        if self
            .contexts
            .iter()
            .any(|context| PaneContextMatch::from((*context, url)).0)
        {
            return true;
        }
        self.url_patterns.iter().any(|pattern| {
            let pattern = pattern.trim();
            if pattern.is_empty() {
                return false;
            }
            if let Some(prefix) = pattern.strip_suffix('*') {
                url.starts_with(prefix)
            } else {
                url == pattern || url.starts_with(pattern)
            }
        })
    }
}
