use std::collections::BTreeSet;
use std::path::PathBuf;

use agent_client_protocol::schema::v1::{
    EnvVariable, HttpHeader, McpCapabilities, McpServer, McpServerHttp, McpServerSse,
    McpServerStdio,
};
use vmux_api::protocol::{ManagedMcpDisclosure, ManagedMcpServer, ManagedMcpTransport};

struct McpProxySpec {
    command: String,
    prefix_args: Vec<String>,
    profile: Option<String>,
    cwd: Option<PathBuf>,
}

impl McpProxySpec {
    fn proxy_server(&self, name: &str) -> McpServer {
        let mut args = self.prefix_args.clone();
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
        McpServer::Stdio(
            McpServerStdio::new(name.to_string(), PathBuf::from(&self.command)).args(args),
        )
    }

    fn compact_gateway_server(&self, compact_names: &[String]) -> McpServer {
        let mut args = self.prefix_args.clone();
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
        McpServer::Stdio(
            McpServerStdio::new("vmux-mcp".to_string(), PathBuf::from(&self.command)).args(args),
        )
    }

    fn builtin_with_compact(
        builtin: &McpServer,
        cwd: Option<&PathBuf>,
        compact_names: &[String],
    ) -> McpServer {
        let McpServer::Stdio(stdio) = builtin else {
            return builtin.clone();
        };
        let mut args = stdio.args.clone();
        if let Some(cwd) = cwd {
            args.push("--cwd".to_string());
            args.push(cwd.to_string_lossy().into_owned());
        }
        args.push("--servers".to_string());
        args.push(compact_names.join(","));
        McpServer::Stdio(
            McpServerStdio::new(stdio.name.clone(), stdio.command.clone())
                .args(args)
                .env(stdio.env.clone()),
        )
    }
}

struct DirectMcpServer<'a>(&'a ManagedMcpServer);

impl TryFrom<DirectMcpServer<'_>> for McpServer {
    type Error = ();

    fn try_from(wrapper: DirectMcpServer<'_>) -> Result<Self, Self::Error> {
        let server = wrapper.0;
        match server.transport {
            ManagedMcpTransport::Stdio => {
                let command = server.command.as_ref().ok_or(())?;
                let env = server
                    .env
                    .iter()
                    .map(|(name, value)| EnvVariable::new(name.clone(), value.clone()))
                    .collect();
                Ok(McpServer::Stdio(
                    McpServerStdio::new(server.name.clone(), PathBuf::from(command))
                        .args(server.args.clone())
                        .env(env),
                ))
            }
            ManagedMcpTransport::Http => {
                let url = server.url.as_ref().ok_or(())?;
                let headers = server
                    .headers
                    .iter()
                    .map(|(name, value)| HttpHeader::new(name.clone(), value.clone()))
                    .collect();
                Ok(McpServer::Http(
                    McpServerHttp::new(server.name.clone(), url.clone()).headers(headers),
                ))
            }
            ManagedMcpTransport::Sse => {
                let url = server.url.as_ref().ok_or(())?;
                let headers = server
                    .headers
                    .iter()
                    .map(|(name, value)| HttpHeader::new(name.clone(), value.clone()))
                    .collect();
                Ok(McpServer::Sse(
                    McpServerSse::new(server.name.clone(), url.clone()).headers(headers),
                ))
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct AcpMcpServers {
    builtin: Option<McpServer>,
    managed: Vec<ManagedMcpServer>,
    proxy: Option<McpProxySpec>,
    pub(super) proxy_command: Option<String>,
    pub(crate) profile: Option<String>,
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
        let proxy = proxy_command.clone().map(|command| McpProxySpec {
            command,
            prefix_args: proxy_prefix_args,
            profile: profile.clone(),
            cwd: Some(cwd.clone()),
        });
        Self {
            builtin,
            managed,
            proxy,
            proxy_command,
            profile,
            cwd: Some(cwd),
        }
    }

    pub(crate) fn for_capabilities(&self, capabilities: &McpCapabilities) -> Vec<McpServer> {
        let mut servers = Vec::new();
        let mut compact_names = BTreeSet::new();
        let mut direct_managed = Vec::new();
        for server in &self.managed {
            if server.disclosure == ManagedMcpDisclosure::Compact && self.proxy.is_some() {
                compact_names.insert(server.name.clone());
            } else {
                direct_managed.push(server);
            }
        }
        let compact_names: Vec<String> = compact_names.into_iter().collect();
        if let Some(builtin) = &self.builtin {
            servers.push(McpProxySpec::builtin_with_compact(
                builtin,
                self.cwd.as_ref(),
                &compact_names,
            ));
        } else if !compact_names.is_empty()
            && let Some(proxy) = &self.proxy
        {
            servers.push(proxy.compact_gateway_server(&compact_names));
        }
        for server in direct_managed {
            let needs_proxy = server.oauth
                || (server.transport == ManagedMcpTransport::Stdio && server.cwd.is_some())
                || (server.transport == ManagedMcpTransport::Http && !capabilities.http)
                || (server.transport == ManagedMcpTransport::Sse && !capabilities.sse);
            if needs_proxy {
                if let Some(proxy) = &self.proxy {
                    servers.push(proxy.proxy_server(&server.name));
                } else {
                    tracing::warn!(
                        target: "acp",
                        server = %server.name,
                        "skipping MCP server requiring vmux mcp-proxy; sidecar unavailable"
                    );
                }
                continue;
            }
            if let Ok(direct) = McpServer::try_from(DirectMcpServer(server)) {
                servers.push(direct);
            }
        }
        servers
    }
}
