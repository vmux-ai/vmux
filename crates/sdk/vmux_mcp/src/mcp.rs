use std::any::TypeId;
use std::collections::BTreeMap;
#[cfg(feature = "host")]
use std::error::Error;
#[cfg(feature = "host")]
use std::fmt;

use bevy_app::{App, Plugin, Startup};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_manifest::manifest::FeatureId;
use vmux_tool::ProviderBinding;
#[cfg(feature = "host")]
use vmux_tool::observation::Handler;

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
        .spawn(ProviderBinding {
            feature: FeatureId(TypeId::of::<crate::Feature>()),
            index: 0,
        })
        .id();
    #[cfg(feature = "host")]
    commands.entity(provider).insert(Handler);
    #[cfg(not(feature = "host"))]
    let _ = provider;
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default)]
    pub servers: BTreeMap<String, ServerManifest>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerManifest {
    pub transport: Transport,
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
pub enum Transport {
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
impl Error for McpDocumentError {}

#[cfg(feature = "host")]
pub struct ConfigDocument {
    document: serde_json::Value,
    toml: bool,
}

#[cfg(feature = "host")]
impl TryFrom<&str> for ConfigDocument {
    type Error = McpDocumentError;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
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
}

#[cfg(feature = "host")]
impl TryFrom<&ConfigDocument> for Vec<(String, serde_json::Value)> {
    type Error = String;

    fn try_from(document: &ConfigDocument) -> Result<Self, Self::Error> {
        let servers = if document.toml {
            document.document.get("mcp_servers")
        } else {
            document
                .document
                .get("mcpServers")
                .or_else(|| document.document.get("mcp_servers"))
        };
        let Some(servers) = servers else {
            return Ok(Vec::new());
        };
        if !document.toml && !servers.is_object() {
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

impl TryFrom<&serde_json::Value> for ServerManifest {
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
                "sse" => Transport::Sse,
                "http" | "streamable-http" => Transport::Http,
                _ => Transport::Stdio,
            })
            .unwrap_or_else(|| {
                if url.is_some() {
                    Transport::Http
                } else {
                    Transport::Stdio
                }
            });
        match transport {
            Transport::Stdio if command.is_none() => {
                return Err("stdio MCP server is missing command".to_string());
            }
            Transport::Http | Transport::Sse if url.is_none() => {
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
