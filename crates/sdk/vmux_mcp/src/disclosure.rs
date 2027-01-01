use std::collections::{BTreeMap, BTreeSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_state::app::{AppExtStates, StatesPlugin};
use bevy_state::state::States;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::task;
use vmux_api::{JsonSchema, JsonSchemaType};
use vmux_ecs::AsyncRuntime;
use vmux_ecs::cli::CliWake;
use vmux_manifest::manifest::{FeatureManifest, ToolDisclosure};
use vmux_tool::{AsyncToolExecution, Catalog, CatalogQuery, Definition};

use crate::ExternalListOutcome;
use crate::bridge::MergedLiveCommands;
use crate::mcp_proxy::{McpEnvConfig, ProcessMcpEnv};
use crate::protocol::{McpConfig, McpOutcome, McpRequestId, McpSet};

#[cfg(test)]
mod tests;

pub(crate) struct DisclosurePlugin;

impl Plugin for DisclosurePlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_insert_with(|| McpEnvConfig::from(ProcessMcpEnv));
        app.init_state::<ToolDisclosureMode>().add_systems(
            Update,
            (start_discovery_list, start_discovery_describe).in_set(McpSet::PrepareTasks),
        );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<StatesPlugin>(),
            "DisclosurePlugin requires StatesPlugin"
        );
    }
}

#[derive(States, Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToolDisclosureMode {
    #[default]
    Compact,
    Full,
}

impl ToolDisclosureMode {
    pub const LIST_TOOLS: &'static str = "vmux_list_tools";
    pub const DESCRIBE_TOOLS: &'static str = "vmux_describe_tools";
    pub const CALL_TOOL: &'static str = "vmux_call_tool";
    pub const FULL_TOOLS_ENV: &'static str = "VMUX_MCP_FULL_TOOLS";
}

impl From<(bool, Option<&str>)> for ToolDisclosureMode {
    fn from((full_flag, env_value): (bool, Option<&str>)) -> Self {
        if full_flag {
            return Self::Full;
        }
        let enabled = env_value.is_some_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            )
        });
        if enabled { Self::Full } else { Self::Compact }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DisclosureCatalog<'a>(pub(crate) &'a [Definition]);

pub(crate) struct CompactTools(pub(crate) Vec<Definition>);

impl From<DisclosureCatalog<'_>> for CompactTools {
    fn from(catalog: DisclosureCatalog<'_>) -> Self {
        let mut tools = Vec::new();
        for definition in catalog.0 {
            if definition.disclosure == ToolDisclosure::Eager && definition.group != "meta" {
                tools.push(definition.clone());
            }
        }
        tools.extend(MetaTools::from(catalog).0);
        Self(tools)
    }
}

pub(crate) struct MetaTools(pub(crate) Vec<Definition>);

impl From<DisclosureCatalog<'_>> for MetaTools {
    fn from(catalog: DisclosureCatalog<'_>) -> Self {
        let groups: BTreeSet<&str> = catalog
            .0
            .iter()
            .map(|definition| definition.group.trim())
            .filter(|group| !group.is_empty() && *group != "meta")
            .collect();
        let group_description = (!groups.is_empty()).then(|| {
            let list = groups.into_iter().collect::<Vec<_>>().join(", ");
            format!("Optional tool group filter (e.g. {list}).")
        });
        let manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
        Self(
            manifest
                .tools
                .iter()
                .filter(|tool| tool.group.as_deref() == Some("meta"))
                .map(|tool| {
                    let mut definition = Definition::from(tool);
                    if definition.name == ToolDisclosureMode::LIST_TOOLS
                        && let Some(description) = &group_description
                    {
                        definition.input_schema = JsonSchema::from((
                            definition.input_schema,
                            "group",
                            description.clone(),
                        ));
                    }
                    definition
                })
                .collect(),
        )
    }
}

#[derive(Component, Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ListToolsQuery {
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    query: Option<String>,
}

impl TryFrom<&Value> for ListToolsQuery {
    type Error = String;

    fn try_from(arguments: &Value) -> Result<Self, Self::Error> {
        if !arguments.is_object() {
            return Err("vmux_list_tools arguments must be a JSON object".to_string());
        }
        serde_json::from_value(arguments.clone())
            .map_err(|error| format!("vmux_list_tools: invalid arguments: {error}"))
    }
}

struct ListToolsRenderer<'a> {
    query: &'a ListToolsQuery,
    definitions: &'a [Definition],
}

impl From<ListToolsRenderer<'_>> for Value {
    fn from(renderer: ListToolsRenderer<'_>) -> Self {
        let group_filter = renderer
            .query
            .group
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase);
        let query_filter = renderer
            .query
            .query
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase);

        let mut available_groups = BTreeSet::new();
        let mut grouped: BTreeMap<String, Vec<(String, Value)>> = BTreeMap::new();
        let mut matched = 0usize;

        for definition in renderer.definitions {
            available_groups.insert(definition.group.clone());
            if let Some(group) = &group_filter
                && definition.group.to_ascii_lowercase() != *group
            {
                continue;
            }
            if let Some(query) = &query_filter {
                let matches_name = definition.name.to_ascii_lowercase().contains(query);
                let matches_group = definition.group.to_ascii_lowercase().contains(query);
                let matches_description =
                    definition.description.to_ascii_lowercase().contains(query);
                if !matches_name && !matches_group && !matches_description {
                    continue;
                }
            }
            matched += 1;
            let first_line = definition
                .description
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("");
            let summary = if let Some(index) = first_line.find(". ")
                && let Some(sentence) = first_line.get(..=index)
                && sentence.chars().count() <= 160
            {
                sentence.to_string()
            } else if first_line.chars().count() <= 160 {
                first_line.to_string()
            } else {
                let mut clipped = String::new();
                for ch in first_line.chars().take(157) {
                    clipped.push(ch);
                }
                if let Some(space) = clipped.rfind(char::is_whitespace) {
                    clipped.truncate(space);
                }
                clipped.push_str("...");
                clipped
            };
            grouped.entry(definition.group.clone()).or_default().push((
                definition.name.clone(),
                json!({
                    "name": definition.name,
                    "group": definition.group,
                    "summary": summary,
                }),
            ));
        }

        let mut groups = serde_json::Map::new();
        for (group, mut entries) in grouped {
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            let items = entries.into_iter().map(|(_, entry)| entry).collect();
            groups.insert(group, Value::Array(items));
        }

        let payload = json!({
            "total": renderer.definitions.len(),
            "matched": matched,
            "available_groups": available_groups.into_iter().collect::<Vec<_>>(),
            "groups": groups,
        });
        json!({
            "content": [{"type": "text", "text": payload.to_string()}]
        })
    }
}

#[derive(Component, Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DescribeToolsQuery {
    names: Vec<String>,
}

impl TryFrom<&Value> for DescribeToolsQuery {
    type Error = String;

    fn try_from(arguments: &Value) -> Result<Self, Self::Error> {
        if !arguments.is_object() {
            return Err("vmux_describe_tools arguments must be a JSON object".to_string());
        }
        let parsed: Self = serde_json::from_value(arguments.clone())
            .map_err(|error| format!("vmux_describe_tools: invalid arguments: {error}"))?;
        if parsed.names.is_empty() {
            return Err("vmux_describe_tools requires at least one tool name".to_string());
        }
        for name in &parsed.names {
            if name.trim().is_empty() {
                return Err("vmux_describe_tools tool names must be non-empty".to_string());
            }
        }
        Ok(parsed)
    }
}

struct DescribeToolsRenderer {
    query: DescribeToolsQuery,
    definitions: Vec<Definition>,
    external: ExternalListOutcome,
}

impl TryFrom<DescribeToolsRenderer> for Value {
    type Error = String;

    fn try_from(renderer: DescribeToolsRenderer) -> Result<Self, Self::Error> {
        let meta = MetaTools::from(DisclosureCatalog(&renderer.definitions)).0;
        let mut seen = BTreeSet::new();
        let mut found = Vec::new();
        let mut missing = Vec::new();

        for requested in &renderer.query.names {
            let trimmed = requested.trim();
            let normalized = trimmed.strip_prefix("vmux_").unwrap_or(trimmed);
            if let Some(ext) = renderer
                .external
                .tools
                .iter()
                .find(|entry| entry.name == trimmed)
            {
                if seen.insert(ext.name.clone()) {
                    found.push(json!({
                        "name": ext.name,
                        "group": ext.server,
                        "disclosure": ToolDisclosure::Lazy,
                        "description": ext.description,
                        "inputSchema": ext.input_schema,
                    }));
                }
                continue;
            }
            let tool = renderer
                .definitions
                .iter()
                .find(|entry| entry.name == trimmed || entry.name == normalized)
                .or_else(|| meta.iter().find(|entry| entry.name == trimmed));
            let Some(tool) = tool else {
                missing.push(trimmed.to_string());
                continue;
            };
            if !seen.insert(tool.name.clone()) {
                continue;
            }
            found.push(json!({
                "name": tool.name,
                "group": tool.group,
                "disclosure": tool.disclosure,
                "description": tool.description,
                "inputSchema": Value::from(&tool.input_schema),
            }));
        }

        if !missing.is_empty() {
            let mut message = format!("unknown tool(s): {}", missing.join(", "));
            if !renderer.external.server_errors.is_empty() {
                let details = renderer
                    .external
                    .server_errors
                    .iter()
                    .map(|(server, err)| format!("{server}: {err}"))
                    .collect::<Vec<_>>()
                    .join("; ");
                message.push_str(&format!(" ({details})"));
            }
            return Err(message);
        }

        let payload = json!({ "tools": found });
        Ok(json!({
            "content": [{"type": "text", "text": payload.to_string()}]
        }))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ExternalCatalog<'a>(pub(crate) &'a ExternalListOutcome);

impl From<ExternalCatalog<'_>> for Vec<Definition> {
    fn from(catalog: ExternalCatalog<'_>) -> Self {
        let mut definitions = Vec::with_capacity(catalog.0.tools.len());
        for tool in &catalog.0.tools {
            let schema = JsonSchema::try_from(tool.input_schema.clone())
                .unwrap_or_else(|_| JsonSchema::from(JsonSchemaType::Object));
            definitions.push(Definition {
                name: tool.name.clone(),
                description: tool.description.clone(),
                input_schema: schema,
                disclosure: ToolDisclosure::Lazy,
                group: tool.server.clone(),
            });
        }
        definitions
    }
}

fn start_discovery_list(
    mut commands: Commands,
    runtime: Option<Res<AsyncRuntime>>,
    wake: Option<Res<CliWake>>,
    configs: Query<&McpConfig>,
    requests: Query<(Entity, &Catalog, &ListToolsQuery), (Added<Catalog>, With<McpRequestId>)>,
) {
    let config = configs.single().ok().cloned();
    for (entity, catalog, query) in &requests {
        let definitions = catalog.0.clone();
        let query = query.clone();
        let external_only = config.as_ref().is_some_and(|cfg| cfg.external_only);
        let profile = config.as_ref().and_then(|cfg| cfg.profile.clone());
        let gateway = config.as_ref().and_then(|cfg| cfg.gateway.clone());
        let group_filter = query.group.clone();
        let mut request = commands.entity(entity);
        request
            .remove::<CatalogQuery>()
            .remove::<Catalog>()
            .remove::<ListToolsQuery>();
        match AsyncToolExecution::try_from((runtime.as_deref(), wake.as_deref(), async move {
            let mut definitions = if external_only {
                Vec::new()
            } else {
                MergedLiveCommands {
                    profile,
                    definitions,
                }
                .await?
            };
            definitions.retain(|definition| definition.group != "meta");
            let external = if let Some(gateway) = gateway {
                task::spawn_blocking(move || ExternalListOutcome::from((&gateway, group_filter)))
                    .await
                    .unwrap_or_default()
            } else {
                ExternalListOutcome::default()
            };
            let catalog = ExternalCatalog(&external);
            definitions.extend(Vec::<Definition>::from(catalog));
            let mut response = Value::from(ListToolsRenderer {
                query: &query,
                definitions: &definitions,
            });
            if (!external.configured_servers.is_empty() || !external.server_errors.is_empty())
                && let Some(text) = response
                    .get("content")
                    .and_then(Value::as_array)
                    .and_then(|items| items.first())
                    .and_then(|item| item.get("text"))
                    .and_then(Value::as_str)
                && let Ok(mut payload) = serde_json::from_str::<Value>(text)
            {
                if let Some(object) = payload.as_object_mut() {
                    let mut groups: BTreeSet<String> = object
                        .get("available_groups")
                        .and_then(Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    for server in &external.configured_servers {
                        groups.insert(server.clone());
                    }
                    object.insert(
                        "available_groups".to_string(),
                        json!(groups.into_iter().collect::<Vec<_>>()),
                    );
                    if !external.server_errors.is_empty() {
                        object.insert("server_errors".to_string(), json!(external.server_errors));
                    }
                }
                response["content"][0]["text"] = Value::String(payload.to_string());
            }
            Ok(response)
        })) {
            Ok(execution) => {
                request.insert(execution);
            }
            Err(error) => {
                request.insert(McpOutcome(Err(error)));
            }
        }
    }
}

fn start_discovery_describe(
    mut commands: Commands,
    runtime: Option<Res<AsyncRuntime>>,
    wake: Option<Res<CliWake>>,
    configs: Query<&McpConfig>,
    requests: Query<(Entity, &Catalog, &DescribeToolsQuery), (Added<Catalog>, With<McpRequestId>)>,
) {
    let config = configs.single().ok().cloned();
    for (entity, catalog, query) in &requests {
        let definitions = catalog.0.clone();
        let query = query.clone();
        let external_only = config.as_ref().is_some_and(|cfg| cfg.external_only);
        let profile = config.as_ref().and_then(|cfg| cfg.profile.clone());
        let gateway = config.as_ref().and_then(|cfg| cfg.gateway.clone());
        let mut external_servers = BTreeSet::new();
        let mut needs_builtin = false;
        for name in &query.names {
            if let Ok(crate::mcp_gateway::QualifiedToolName(server, _)) =
                crate::mcp_gateway::QualifiedToolName::try_from(name.trim())
            {
                external_servers.insert(server.to_string());
            } else {
                needs_builtin = true;
            }
        }
        let external_servers: Vec<String> = external_servers.into_iter().collect();
        let mut request = commands.entity(entity);
        request
            .remove::<CatalogQuery>()
            .remove::<Catalog>()
            .remove::<DescribeToolsQuery>();
        let future = async move {
            let definitions = if external_only || !needs_builtin {
                Vec::new()
            } else {
                MergedLiveCommands {
                    profile,
                    definitions,
                }
                .await?
            };
            let external = if !external_servers.is_empty()
                && let Some(gateway) = gateway
            {
                task::spawn_blocking(move || {
                    ExternalListOutcome::from((&gateway, external_servers))
                })
                .await
                .unwrap_or_default()
            } else {
                ExternalListOutcome::default()
            };
            Value::try_from(DescribeToolsRenderer {
                query,
                definitions,
                external,
            })
        };
        match AsyncToolExecution::try_from((runtime.as_deref(), wake.as_deref(), future)) {
            Ok(execution) => {
                request.insert(execution);
            }
            Err(error) => {
                request.insert(McpOutcome(Err(error)));
            }
        }
    }
}
