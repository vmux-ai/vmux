use std::collections::BTreeMap;
#[cfg(feature = "host")]
use std::fmt;

use bevy_app::{App, Plugin, Startup};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_tool::ToolProviderBinding;

pub struct McpToolPlugin;

impl Plugin for McpToolPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "host")]
        app.add_plugins(crate::mcp_inventory::McpInventoryPlugin);
        app.add_systems(Startup, spawn);
    }
}

fn spawn(mut commands: Commands) {
    let provider = commands
        .spawn(ToolProviderBinding::new::<crate::Feature>(0))
        .id();
    #[cfg(feature = "host")]
    commands
        .entity(provider)
        .insert(vmux_tool::observation::Handler);
    #[cfg(not(feature = "host"))]
    let _ = provider;
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpManifest {
    #[serde(default)]
    pub servers: BTreeMap<String, McpServerManifest>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerManifest {
    pub transport: McpTransport,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub header_env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bearer_token_env_var: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpTransport {
    #[default]
    Stdio,
    Http,
    Sse,
}

#[cfg(feature = "host")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpDocumentError {
    Parse(String),
    Convert(String),
}

#[cfg(feature = "host")]
impl fmt::Display for McpDocumentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(detail) | Self::Convert(detail) => formatter.write_str(detail),
        }
    }
}

#[cfg(feature = "host")]
impl std::error::Error for McpDocumentError {}

#[cfg(feature = "host")]
pub struct McpConfigDocument {
    document: serde_json::Value,
    toml: bool,
}

#[cfg(feature = "host")]
impl McpConfigDocument {
    pub fn parse(source: &str) -> Result<Self, McpDocumentError> {
        if let Ok(document) = serde_json::from_str::<serde_json::Value>(source) {
            return Ok(Self {
                document,
                toml: false,
            });
        }
        let document: toml::Value =
            toml::from_str(source).map_err(|error| McpDocumentError::Parse(error.to_string()))?;
        let document = serde_json::to_value(document)
            .map_err(|error| McpDocumentError::Convert(error.to_string()))?;
        Ok(Self {
            document,
            toml: true,
        })
    }

    pub(crate) fn entries(&self) -> Result<Vec<(String, serde_json::Value)>, String> {
        let servers = if self.toml {
            self.document.get("mcp_servers")
        } else {
            self.document
                .get("mcpServers")
                .or_else(|| self.document.get("mcp_servers"))
        };
        let Some(servers) = servers else {
            return Ok(Vec::new());
        };
        if !self.toml && !servers.is_object() {
            return Ok(Vec::new());
        }
        let mut entries = Vec::new();
        match servers {
            serde_json::Value::Object(servers) => {
                for (name, value) in servers {
                    entries.push((name.clone(), value.clone()));
                }
            }
            serde_json::Value::Array(servers) => {
                for entry in servers {
                    let name = entry
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .ok_or("MCP server is missing name")?;
                    entries.push((name.to_string(), entry.clone()));
                }
            }
            _ => return Err("mcp_servers must be a table or array".to_string()),
        }
        Ok(entries)
    }
}

impl TryFrom<&serde_json::Value> for McpServerManifest {
    type Error = String;

    fn try_from(value: &serde_json::Value) -> Result<Self, Self::Error> {
        let object = value.as_object().ok_or("MCP server must be an object")?;
        let string_field = |field: &str| {
            object
                .get(field)
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        };
        let string_map_field = |field: &str| {
            object
                .get(field)
                .and_then(serde_json::Value::as_object)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|(name, value)| {
                            value
                                .as_str()
                                .map(|value| (name.clone(), value.to_string()))
                        })
                        .collect::<BTreeMap<String, String>>()
                })
        };
        let command = string_field("command");
        let url = string_field("url");
        let transport = string_field("transport")
            .or_else(|| string_field("type"))
            .map(|transport| match transport.as_str() {
                "sse" => McpTransport::Sse,
                "http" | "streamable-http" => McpTransport::Http,
                _ => McpTransport::Stdio,
            })
            .unwrap_or_else(|| {
                if url.is_some() {
                    McpTransport::Http
                } else {
                    McpTransport::Stdio
                }
            });
        match transport {
            McpTransport::Stdio if command.is_none() => {
                return Err("stdio MCP server is missing command".to_string());
            }
            McpTransport::Http | McpTransport::Sse if url.is_none() => {
                return Err("remote MCP server is missing url".to_string());
            }
            _ => {}
        }
        let args = object
            .get("args")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_string)
            .collect();
        let headers = string_map_field("headers")
            .or_else(|| string_map_field("http_headers"))
            .unwrap_or_default();
        Ok(Self {
            transport,
            command,
            args,
            env: string_map_field("env").unwrap_or_default(),
            cwd: string_field("cwd"),
            url,
            headers,
            header_env: string_map_field("env_http_headers").unwrap_or_default(),
            bearer_token_env_var: string_field("bearer_token_env_var"),
        })
    }
}
