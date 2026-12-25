use std::collections::{BTreeMap, BTreeSet};

use bevy::state::app::{AppExtStates, StatesPlugin};
use bevy::state::state::States;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use vmux_api::JsonSchema;
use vmux_feature::manifest::ToolDisclosure;
use vmux_tool::{ToolCatalog, ToolCatalogRequest, ToolDefinition, ToolExecutor};

use crate::bridge::AgentBridge;
use crate::mcp_proxy::{McpEnvConfig, ProcessMcpEnv};
use crate::protocol::{McpConfig, McpRequestId, McpSet};
use crate::{ExternalListOutcome, McpGateway};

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

    pub fn from_flag(full_flag: bool) -> Self {
        let env = McpEnvConfig::from(ProcessMcpEnv);
        Self::from_env_and_flag(
            full_flag,
            env.vars.get(Self::FULL_TOOLS_ENV).map(String::as_str),
        )
    }

    pub fn from_env_and_flag(full_flag: bool, env_value: Option<&str>) -> Self {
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
pub(crate) struct DisclosureCatalog<'a>(pub(crate) &'a [ToolDefinition]);

impl DisclosureCatalog<'_> {
    pub(crate) fn compact_tools(self) -> Vec<ToolDefinition> {
        let mut tools = Vec::new();
        for definition in self.0 {
            if definition.disclosure == ToolDisclosure::Eager && definition.group != "meta" {
                tools.push(definition.clone());
            }
        }
        tools.extend(self.meta_tools());
        tools
    }

    pub(crate) fn meta_tools(self) -> Vec<ToolDefinition> {
        let groups: BTreeSet<&str> = self
            .0
            .iter()
            .map(|definition| definition.group.trim())
            .filter(|group| !group.is_empty() && *group != "meta")
            .collect();
        let group_description = (!groups.is_empty()).then(|| {
            let list = groups.into_iter().collect::<Vec<_>>().join(", ");
            format!("Optional tool group filter (e.g. {list}).")
        });
        crate::Feature::MANIFEST
            .manifest()
            .tools
            .iter()
            .filter(|tool| tool.group.as_deref() == Some("meta"))
            .map(|tool| {
                let mut definition = ToolDefinition::from(tool);
                if definition.name == ToolDisclosureMode::LIST_TOOLS
                    && let Some(description) = &group_description
                {
                    definition
                        .input_schema
                        .set_property_description("group", description.clone());
                }
                definition
            })
            .collect()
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

impl ListToolsQuery {
    pub(crate) fn parse(arguments: &Value) -> Result<Self, String> {
        if !arguments.is_object() {
            return Err("vmux_list_tools arguments must be a JSON object".to_string());
        }
        serde_json::from_value(arguments.clone())
            .map_err(|error| format!("vmux_list_tools: invalid arguments: {error}"))
    }
}

struct ListToolsRenderer<'a> {
    query: &'a ListToolsQuery,
    definitions: &'a [ToolDefinition],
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

impl DescribeToolsQuery {
    pub(crate) fn parse(arguments: &Value) -> Result<Self, String> {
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
    definitions: Vec<ToolDefinition>,
    external: ExternalListOutcome,
}

impl DescribeToolsRenderer {
    fn render(&self) -> Result<Value, String> {
        let meta = DisclosureCatalog(&self.definitions).meta_tools();
        let mut seen = BTreeSet::new();
        let mut found = Vec::new();
        let mut missing = Vec::new();

        for requested in &self.query.names {
            let trimmed = requested.trim();
            let normalized = trimmed.strip_prefix("vmux_").unwrap_or(trimmed);
            if let Some(ext) = self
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
            let tool = self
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
            if !self.external.server_errors.is_empty() {
                let details = self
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

impl From<ExternalCatalog<'_>> for Vec<ToolDefinition> {
    fn from(catalog: ExternalCatalog<'_>) -> Self {
        let mut definitions = Vec::with_capacity(catalog.0.tools.len());
        for tool in &catalog.0.tools {
            let schema = JsonSchema::try_from(tool.input_schema.clone())
                .unwrap_or_else(|_| JsonSchema::object());
            definitions.push(ToolDefinition {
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

impl ExternalCatalog<'_> {
    fn merge_list_payload(&self, mut response: Value) -> Value {
        if self.0.configured_servers.is_empty() && self.0.server_errors.is_empty() {
            return response;
        }
        let Some(text) = response
            .get("content")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
        else {
            return response;
        };
        let Ok(mut payload) = serde_json::from_str::<Value>(text) else {
            return response;
        };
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
            for server in &self.0.configured_servers {
                groups.insert(server.clone());
            }
            object.insert(
                "available_groups".to_string(),
                json!(groups.into_iter().collect::<Vec<_>>()),
            );
            if !self.0.server_errors.is_empty() {
                object.insert("server_errors".to_string(), json!(self.0.server_errors));
            }
        }
        response["content"][0]["text"] = Value::String(payload.to_string());
        response
    }
}

fn start_discovery_list(
    mut commands: Commands,
    executor: ToolExecutor,
    configs: Query<&McpConfig>,
    requests: Query<
        (Entity, &ToolCatalog, &ListToolsQuery),
        (Added<ToolCatalog>, With<McpRequestId>),
    >,
) {
    let config = configs.single().ok().cloned();
    for (entity, catalog, query) in &requests {
        let definitions = catalog.0.clone();
        let query = query.clone();
        let external_only = config.as_ref().is_some_and(|cfg| cfg.external_only);
        let profile = config.as_ref().and_then(|cfg| cfg.profile.clone());
        let gateway = config.as_ref().and_then(|cfg| cfg.gateway.clone());
        let group_filter = query.group.clone();
        commands
            .entity(entity)
            .remove::<ToolCatalogRequest>()
            .remove::<ToolCatalog>()
            .remove::<ListToolsQuery>()
            .insert(executor.spawn(async move {
                let mut definitions = if external_only {
                    Vec::new()
                } else {
                    AgentBridge(profile)
                        .merge_live_commands(definitions)
                        .await?
                };
                definitions.retain(|definition| definition.group != "meta");
                let external = if let Some(gateway) = gateway {
                    tokio::task::spawn_blocking(move || gateway.list_tools(group_filter))
                        .await
                        .unwrap_or_default()
                } else {
                    ExternalListOutcome::default()
                };
                let catalog = ExternalCatalog(&external);
                definitions.extend(Vec::<ToolDefinition>::from(catalog));
                let rendered = Value::from(ListToolsRenderer {
                    query: &query,
                    definitions: &definitions,
                });
                Ok(catalog.merge_list_payload(rendered))
            }));
    }
}

fn start_discovery_describe(
    mut commands: Commands,
    executor: ToolExecutor,
    configs: Query<&McpConfig>,
    requests: Query<
        (Entity, &ToolCatalog, &DescribeToolsQuery),
        (Added<ToolCatalog>, With<McpRequestId>),
    >,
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
            if let Some((server, _)) = McpGateway::split_qualified_name(name.trim()) {
                external_servers.insert(server.to_string());
            } else {
                needs_builtin = true;
            }
        }
        let external_servers: Vec<String> = external_servers.into_iter().collect();
        commands
            .entity(entity)
            .remove::<ToolCatalogRequest>()
            .remove::<ToolCatalog>()
            .remove::<DescribeToolsQuery>()
            .insert(executor.spawn(async move {
                let definitions = if external_only || !needs_builtin {
                    Vec::new()
                } else {
                    AgentBridge(profile)
                        .merge_live_commands(definitions)
                        .await?
                };
                let external = if !external_servers.is_empty()
                    && let Some(gateway) = gateway
                {
                    tokio::task::spawn_blocking(move || gateway.describe_servers(external_servers))
                        .await
                        .unwrap_or_default()
                } else {
                    ExternalListOutcome::default()
                };
                DescribeToolsRenderer {
                    query,
                    definitions,
                    external,
                }
                .render()
            }));
    }
}
