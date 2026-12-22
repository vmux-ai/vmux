use serde::{Deserialize, Serialize};
use vmux_api::JsonSchema;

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
    #[serde(default = "Command::native_menu")]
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

impl Command {
    fn native_menu() -> bool {
        true
    }
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CommandToolbar {
    pub icon: vmux_api::BuiltinIcon,
    #[serde(default)]
    pub rank: i32,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandBarEntry {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_message_id: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub subtitle_message_id: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub leading: String,
    #[serde(default)]
    pub trailing: String,
    #[serde(default)]
    pub badge: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub query_prefix: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub rank: i32,
    #[serde(default = "CommandBarEntry::close")]
    pub close: bool,
}

impl CommandBarEntry {
    fn close() -> bool {
        true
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

impl Tool {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(group) = &self.group
            && group.trim().is_empty()
        {
            return Err(format!("tool {} has empty group", self.name));
        }
        if let Some(flag) = &self.flag
            && !crate::flag::Declaration::is_valid_key(flag)
        {
            return Err(format!("invalid tool flag key {flag} for {}", self.name));
        }
        self.input_schema
            .validate()
            .map_err(|error| format!("invalid tool input schema: {error}"))
    }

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

impl PaneContext {
    pub fn matches_url(self, url: &str) -> bool {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return false;
        }
        match self {
            Self::Any => true,
            Self::Web => trimmed.starts_with("http://") || trimmed.starts_with("https://"),
            Self::Editor => trimmed.starts_with("file://") || trimmed.starts_with("vmux://editor/"),
            Self::Git => {
                trimmed
                    .get(..6)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("git://"))
                    || trimmed
                        .get(..11)
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("vmux://git/"))
            }
            Self::Terminal => trimmed.starts_with("vmux://terminal/"),
            Self::Knowledge => trimmed.starts_with("vmux://knowledge/"),
            Self::Containers => {
                trimmed.starts_with("vmux://vm/")
                    || trimmed.starts_with("vmux://docker/")
                    || trimmed.starts_with("vmux://containers/")
            }
            Self::Sessions => trimmed.starts_with("vmux://sessions/"),
            Self::Simulator => trimmed.starts_with("vmux://simulator/"),
        }
    }

    pub fn matches_any(
        contexts: &[Self],
        patterns: &[String],
        url: &str,
        default_web: bool,
    ) -> bool {
        if contexts.is_empty() && patterns.is_empty() {
            return default_web && Self::Web.matches_url(url);
        }
        if contexts.iter().any(|context| context.matches_url(url)) {
            return true;
        }
        patterns.iter().any(|pattern| {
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
        PaneContext::matches_any(&self.contexts, &self.url_patterns, url, false)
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

impl AgentWorkflow {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("workflow requires an id".into());
        }
        let slash = self.slash.trim();
        if slash.is_empty() || slash.chars().any(char::is_whitespace) || slash.starts_with('/') {
            return Err(format!("workflow {} has invalid slash name", self.id));
        }
        if self.title.trim().is_empty() {
            return Err(format!("workflow {} requires a title", self.id));
        }
        if self.prompt.trim().is_empty() {
            return Err(format!("workflow {} requires a prompt", self.id));
        }
        for tool in self.default_tools.iter().chain(self.optional_tools.iter()) {
            if tool.trim().is_empty() {
                return Err(format!("workflow {} has empty tool name", self.id));
            }
        }
        Ok(())
    }

    pub fn has_surface(&self, surface: WorkflowSurface) -> bool {
        self.surfaces.contains(&surface)
    }

    pub fn exposed_in_pane_menu(&self) -> bool {
        self.has_surface(WorkflowSurface::PaneAgentMenu)
            || self.has_surface(WorkflowSurface::BrowserToolbar)
    }

    pub fn matches_url(&self, url: &str) -> bool {
        PaneContext::matches_any(&self.contexts, &self.url_patterns, url, true)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub enum DemoCategory {
    Everyday,
    Developers,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DemoChapterManifest {
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DemoManifest {
    pub slug: String,
    pub category: DemoCategory,
    #[serde(default)]
    pub tags: Vec<String>,
    pub title: String,
    pub lead: String,
    pub prompt: String,
    #[serde(default)]
    pub try_url: Option<String>,
    pub chapters: Vec<DemoChapterManifest>,
}

impl DemoManifest {
    pub fn validate(&self) -> Result<(), String> {
        let slug = self.slug.trim();
        if slug.is_empty()
            || !slug
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
        {
            return Err(format!("demo '{}' has invalid slug", self.slug));
        }
        if self.title.trim().is_empty() || self.lead.trim().is_empty() {
            return Err(format!("demo '{}' requires title and lead", self.slug));
        }
        if self.prompt.trim().is_empty() {
            return Err(format!("demo '{}' requires a prompt", self.slug));
        }
        if self.prompt.to_ascii_lowercase().contains("vmux.ai") {
            return Err(format!(
                "demo '{}' prompt must not use self-referential vmux.ai content",
                self.slug
            ));
        }
        if let Some(url) = self.try_url.as_deref() {
            let trimmed = url.trim();
            if trimmed.is_empty()
                || !trimmed.contains("://")
                || trimmed
                    .chars()
                    .any(|ch| ch.is_whitespace() || ch.is_control())
            {
                return Err(format!(
                    "demo '{}' has invalid try_url '{}'",
                    self.slug, url
                ));
            }
        }
        if self.chapters.is_empty() {
            return Err(format!(
                "demo '{}' requires at least one chapter",
                self.slug
            ));
        }
        for chapter in &self.chapters {
            if chapter.title.trim().is_empty() {
                return Err(format!("demo '{}' has empty chapter title", self.slug));
            }
        }
        Ok(())
    }
}
