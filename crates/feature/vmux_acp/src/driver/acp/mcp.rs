use std::collections::BTreeSet;
use std::path::PathBuf;

use agent_client_protocol::schema::v1::{
    EnvVariable, HttpHeader, McpCapabilities, McpServer, McpServerHttp, McpServerSse,
    McpServerStdio,
};
use vmux_api::protocol::{ManagedMcpDisclosure, ManagedMcpServer, ManagedMcpTransport};

#[derive(Default)]
pub(crate) struct AcpMcpServers {
    builtin: Option<McpServer>,
    managed: Vec<ManagedMcpServer>,
    pub(super) proxy_command: Option<String>,
    proxy_prefix_args: Vec<String>,
    pub(super) profile: Option<String>,
    cwd: Option<PathBuf>,
}

impl AcpMcpServers {
    pub(crate) fn from_sources(
        mcp_command: Option<String>,
        mcp_args: Vec<String>,
        managed_mcp_servers: Vec<ManagedMcpServer>,
        cwd: PathBuf,
    ) -> Self {
        let subcommand_index = mcp_args
            .iter()
            .position(|arg| arg == "--")
            .map(|index| index + 1)
            .unwrap_or(0);
        let tail = mcp_args.get(subcommand_index..).unwrap_or(&[]);
        let profile = tail
            .windows(2)
            .find_map(|pair| (pair[0] == "--profile").then(|| pair[1].clone()));
        let proxy_prefix_args = mcp_args[..subcommand_index].to_vec();
        let proxy_command = mcp_command.clone();
        let has_builtin_mcp = tail.first().map(String::as_str) == Some("mcp");
        let builtin = has_builtin_mcp
            .then_some(mcp_command)
            .flatten()
            .map(|command| {
                McpServer::Stdio(McpServerStdio::new("vmux", PathBuf::from(command)).args(mcp_args))
            });
        let managed = managed_mcp_servers
            .into_iter()
            .filter(|server| !server.name.trim().is_empty() && server.name != "vmux")
            .collect();
        Self {
            builtin,
            managed,
            proxy_command,
            proxy_prefix_args,
            profile,
            cwd: Some(cwd),
        }
    }

    fn proxy_server(&self, name: &str) -> Option<McpServer> {
        let command = self.proxy_command.as_ref()?;
        let mut args = self.proxy_prefix_args.clone();
        args.push("mcp-proxy".to_string());
        args.push("--server".to_string());
        args.push(name.to_string());
        if let Some(profile) = &self.profile {
            args.push("--profile".to_string());
            args.push(profile.clone());
        }
        if let Some(cwd) = &self.cwd {
            args.push("--cwd".to_string());
            args.push(cwd.to_string_lossy().into_owned());
        }
        Some(McpServer::Stdio(
            McpServerStdio::new(name.to_string(), PathBuf::from(command)).args(args),
        ))
    }

    fn compact_gateway_server(&self, compact_names: &[String]) -> Option<McpServer> {
        let command = self.proxy_command.as_ref()?;
        let mut args = self.proxy_prefix_args.clone();
        args.push("mcp".to_string());
        args.push("--external-only".to_string());
        if let Some(profile) = &self.profile {
            args.push("--profile".to_string());
            args.push(profile.clone());
        }
        if let Some(cwd) = &self.cwd {
            args.push("--cwd".to_string());
            args.push(cwd.to_string_lossy().into_owned());
        }
        args.push("--servers".to_string());
        args.push(compact_names.join(","));
        Some(McpServer::Stdio(
            McpServerStdio::new("vmux-mcp".to_string(), PathBuf::from(command)).args(args),
        ))
    }

    fn builtin_with_compact(&self, compact_names: &[String]) -> Option<McpServer> {
        let builtin = self.builtin.as_ref()?;
        if compact_names.is_empty() {
            return Some(builtin.clone());
        }
        let McpServer::Stdio(stdio) = builtin else {
            return Some(builtin.clone());
        };
        let mut args = stdio.args.clone();
        if let Some(cwd) = &self.cwd {
            args.push("--cwd".to_string());
            args.push(cwd.to_string_lossy().into_owned());
        }
        args.push("--servers".to_string());
        args.push(compact_names.join(","));
        Some(McpServer::Stdio(
            McpServerStdio::new(stdio.name.clone(), stdio.command.clone())
                .args(args)
                .env(stdio.env.clone()),
        ))
    }

    pub(crate) fn for_capabilities(&self, capabilities: &McpCapabilities) -> Vec<McpServer> {
        let mut servers = Vec::new();
        let mut compact_names = BTreeSet::new();
        let mut direct_managed = Vec::new();
        for server in &self.managed {
            if server.disclosure == ManagedMcpDisclosure::Compact && self.proxy_command.is_some() {
                compact_names.insert(server.name.clone());
            } else {
                direct_managed.push(server);
            }
        }
        let compact_names: Vec<String> = compact_names.into_iter().collect();
        if let Some(builtin) = self.builtin_with_compact(&compact_names) {
            servers.push(builtin);
        } else if !compact_names.is_empty()
            && let Some(gateway) = self.compact_gateway_server(&compact_names)
        {
            servers.push(gateway);
        }
        for server in direct_managed {
            let needs_proxy = server.oauth
                || (server.transport == ManagedMcpTransport::Stdio && server.cwd.is_some())
                || (server.transport == ManagedMcpTransport::Http && !capabilities.http)
                || (server.transport == ManagedMcpTransport::Sse && !capabilities.sse);
            if needs_proxy {
                if let Some(proxied) = self.proxy_server(&server.name) {
                    servers.push(proxied);
                } else {
                    tracing::warn!(
                        target: "acp",
                        server = %server.name,
                        "skipping MCP server requiring vmux mcp-proxy; sidecar unavailable"
                    );
                }
                continue;
            }
            match server.transport {
                ManagedMcpTransport::Stdio => {
                    let Some(command) = &server.command else {
                        continue;
                    };
                    let env = server
                        .env
                        .iter()
                        .map(|(name, value)| EnvVariable::new(name.clone(), value.clone()))
                        .collect();
                    servers.push(McpServer::Stdio(
                        McpServerStdio::new(server.name.clone(), PathBuf::from(command))
                            .args(server.args.clone())
                            .env(env),
                    ));
                }
                ManagedMcpTransport::Http => {
                    let Some(url) = &server.url else {
                        continue;
                    };
                    let headers = server
                        .headers
                        .iter()
                        .map(|(name, value)| HttpHeader::new(name.clone(), value.clone()))
                        .collect();
                    servers.push(McpServer::Http(
                        McpServerHttp::new(server.name.clone(), url.clone()).headers(headers),
                    ));
                }
                ManagedMcpTransport::Sse => {
                    let Some(url) = &server.url else {
                        continue;
                    };
                    let headers = server
                        .headers
                        .iter()
                        .map(|(name, value)| HttpHeader::new(name.clone(), value.clone()))
                        .collect();
                    servers.push(McpServer::Sse(
                        McpServerSse::new(server.name.clone(), url.clone()).headers(headers),
                    ));
                }
            }
        }
        servers
    }
}
