use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use vmux_http::client::{HttpClient as Client, HttpClientConfig, RedirectPolicy};
use vmux_profile::{Profile, ProfilePaths};

use crate::mcp_config::{McpResolvedServer, McpServerSpec};
use crate::mcp_oauth::{McpOauthError, McpOauthFlow};
use crate::proxy::{McpConfigLoader, StdioRelay};

use relay::ProxyHeaderBuilder;
pub(crate) use relay::{HttpRelay, McpEnvConfig, ProcessMcpEnv};

mod relay;
mod stdio;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpProxyError {
    HttpClient(String),
    Oauth(McpOauthError),
    ServerDisabled(String),
    ServerUntrusted(String),
    Relay(String),
    Resolve(String),
}

impl fmt::Display for McpProxyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HttpClient(detail) | Self::Relay(detail) | Self::Resolve(detail) => {
                formatter.write_str(detail)
            }
            Self::Oauth(error) => error.fmt(formatter),
            Self::ServerDisabled(id) => write!(formatter, "MCP server \"{id}\" is disabled"),
            Self::ServerUntrusted(id) => write!(
                formatter,
                "MCP server \"{id}\" is untrusted; run `vmux tools mcp trust {id}`"
            ),
        }
    }
}

impl std::error::Error for McpProxyError {}

impl From<McpOauthError> for McpProxyError {
    fn from(error: McpOauthError) -> Self {
        Self::Oauth(error)
    }
}

pub struct McpProxy {
    server: McpResolvedServer,
    relay: HttpRelay,
    workspace_root: Option<PathBuf>,
    runtime: vmux_ecs::TokioRuntime,
}

impl McpProxy {
    pub fn new(
        server: McpResolvedServer,
        profile: Profile,
        paths: ProfilePaths,
        workspace_root: Option<PathBuf>,
    ) -> Result<Self, McpProxyError> {
        let client = Client::new(HttpClientConfig {
            timeout: Duration::from_secs(120),
            redirect: RedirectPolicy::None,
            ..Default::default()
        })
        .map_err(|error| McpProxyError::HttpClient(error.to_string()))?;
        let oauth = if server.spec.oauth_config().is_some() {
            Some(McpOauthFlow::for_profile(profile, paths)?)
        } else {
            None
        };
        let relay = HttpRelay::new(ProxyHeaderBuilder::new(server.id.clone(), oauth), client);
        Ok(Self {
            server,
            relay,
            workspace_root,
            runtime: vmux_ecs::TokioRuntime::new(),
        })
    }

    pub fn run_stdio(self) -> Result<(), McpProxyError> {
        if !self.server.enabled {
            return Err(McpProxyError::ServerDisabled(self.server.id));
        }
        if !self.server.trusted {
            return Err(McpProxyError::ServerUntrusted(self.server.id));
        }
        match self.server.spec {
            McpServerSpec::Stdio {
                command,
                args,
                env,
                cwd,
                ..
            } => {
                let cwd = cwd
                    .as_deref()
                    .map(str::trim)
                    .filter(|raw| !raw.is_empty())
                    .map(PathBuf::from)
                    .map(|path| match (&self.workspace_root, path.is_absolute()) {
                        (Some(root), false) => root.join(path),
                        _ => path,
                    });
                StdioRelay {
                    command,
                    args,
                    env,
                    cwd,
                    runtime: self.runtime.handle.clone(),
                }
                .run()
                .map_err(McpProxyError::Relay)
            }
            spec => stdio::RemoteStdioLoop::new(&self.relay, &spec, &self.runtime.handle)
                .run()
                .map_err(McpProxyError::Relay),
        }
    }

    pub(crate) fn relay(&self) -> &HttpRelay {
        &self.relay
    }

    pub fn resolve_server(
        config_dir: &Path,
        profile_dir: &Path,
        cwd: Option<&Path>,
        server_id: &str,
    ) -> Result<(McpResolvedServer, Option<PathBuf>), McpProxyError> {
        McpConfigLoader {
            config_dir: config_dir.to_path_buf(),
            profile_dir: profile_dir.to_path_buf(),
            cwd: cwd.map(Path::to_path_buf),
        }
        .resolve_server(server_id)
        .map_err(McpProxyError::Resolve)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::{Cursor, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};
    use vmux_profile::mcp_credentials::McpOauthCredentials;

    use super::stdio::{HttpStdioLoop, SseStdioLoop};
    use super::*;
    use crate::mcp_config::McpAuthSpec;

    #[test]
    fn http_proxy_refreshes_oauth_token_on_401_and_decodes_sse_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let server_thread = std::thread::spawn(move || {
            for step in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let count = stream.read(&mut buf).unwrap();
                let request = String::from_utf8_lossy(&buf[..count]);
                let response = match step {
                    0 => {
                        assert!(request.contains("Bearer expired-token"));
                        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_string()
                    }
                    1 => {
                        assert!(request.contains("refresh-tok-1"));
                        let body = r#"{"access_token":"fresh-token","refresh_token":"refresh-tok-2","expires_in":3600}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    }
                    _ => {
                        assert!(request.contains("Bearer fresh-token"));
                        let body = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"tools\":[]}}\n\n";
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nMcp-Session-Id: sess-42\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    }
                };
                stream.write_all(response.as_bytes()).unwrap();
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let url = format!("{base}/mcp");
        let oauth = McpOauthFlow::for_loopback_test(dir.path().to_path_buf(), "test".into());
        oauth
            .store_credentials(
                "linear-vmx",
                &McpOauthCredentials {
                    account: None,
                    token_endpoint: format!("{base}/token"),
                    client_id: "cid".into(),
                    client_secret: None,
                    access_token: "expired-token".into(),
                    refresh_token: Some("refresh-tok-1".into()),
                    expires_at: McpOauthCredentials::expires_at(Some(3600)),
                    scope: "read write".into(),
                    resource: url.clone(),
                },
            )
            .unwrap();

        let relay = HttpRelay::new(
            ProxyHeaderBuilder::new("linear-vmx".into(), Some(oauth)),
            Client::new(HttpClientConfig::default()).unwrap(),
        );
        let mut input = Cursor::new(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n");
        let mut output = Vec::new();
        HttpStdioLoop::new(
            &relay,
            &url,
            &BTreeMap::new(),
            &BTreeMap::new(),
            None,
            &McpAuthSpec::OAuth {
                scopes: vec!["read".into()],
            },
        )
        .run(&mut input, &mut output)
        .unwrap();
        let line = String::from_utf8(output).unwrap();
        let decoded: Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(decoded["id"], 1);
        assert_eq!(decoded["result"]["tools"], json!([]));
        assert_eq!(relay.session_id().as_deref(), Some("sess-42"));
        assert_eq!(
            relay
                .oauth()
                .unwrap()
                .load_credentials("linear-vmx")
                .unwrap()
                .unwrap()
                .access_token,
            "fresh-token"
        );
        server_thread.join().unwrap();
    }

    struct DelayedEofReader {
        data: Cursor<Vec<u8>>,
        wait_on_eof: Option<std::sync::mpsc::Receiver<()>>,
    }

    impl Read for DelayedEofReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let count = self.data.read(buf)?;
            if count == 0
                && let Some(rx) = self.wait_on_eof.take()
            {
                let _ = rx.recv_timeout(Duration::from_secs(2));
            }
            Ok(count)
        }
    }

    #[test]
    fn sse_proxy_streams_async_response_with_oauth_resource_url_and_rejects_cross_origin() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let (eof_tx, eof_rx) = std::sync::mpsc::channel::<()>();
        let server_thread = std::thread::spawn(move || {
            let (mut sse_stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let count = sse_stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..count]);
            assert!(req.contains("GET /sse"));
            assert!(req.contains("Bearer sse-tok"));
            sse_stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n",
                )
                .unwrap();
            let ep = "event: endpoint\ndata: /messages?session=1\n\n";
            let chunk = format!("{:x}\r\n{ep}\r\n", ep.len());
            sse_stream.write_all(chunk.as_bytes()).unwrap();
            sse_stream.flush().unwrap();

            let (mut post_stream, _) = listener.accept().unwrap();
            let mut post_buf = [0u8; 4096];
            let post_count = post_stream.read(&mut post_buf).unwrap();
            let post_req = String::from_utf8_lossy(&post_buf[..post_count]);
            assert!(post_req.contains("POST /messages?session=1"));
            assert!(post_req.contains("Bearer sse-tok"));
            post_stream
                .write_all(
                    b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();

            let msg =
                "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{\"ok\":true}}\n\n";
            let msg_chunk = format!("{:x}\r\n{msg}\r\n0\r\n\r\n", msg.len());
            sse_stream.write_all(msg_chunk.as_bytes()).unwrap();
            sse_stream.flush().unwrap();
            let _ = done_rx.recv();
        });

        let dir = tempfile::tempdir().unwrap();
        let sse_url = format!("{base}/sse");
        let oauth = McpOauthFlow::for_loopback_test(dir.path().to_path_buf(), "test".into());
        oauth
            .store_credentials(
                "sse-srv",
                &McpOauthCredentials {
                    account: None,
                    token_endpoint: format!("{base}/token"),
                    client_id: "cid".into(),
                    client_secret: None,
                    access_token: "sse-tok".into(),
                    refresh_token: Some("rt".into()),
                    expires_at: McpOauthCredentials::expires_at(Some(3600)),
                    scope: String::new(),
                    resource: sse_url.clone(),
                },
            )
            .unwrap();

        let relay = HttpRelay::new(
            ProxyHeaderBuilder::new("sse-srv".into(), Some(oauth)),
            Client::new(HttpClientConfig::default()).unwrap(),
        );
        let output = Arc::new(Mutex::new(Vec::<u8>::new()));
        let watcher_out = Arc::clone(&output);
        let watcher = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while watcher_out.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = eof_tx.send(());
        });
        let mut input = std::io::BufReader::new(DelayedEofReader {
            data: Cursor::new(b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n".to_vec()),
            wait_on_eof: Some(eof_rx),
        });
        let runtime = vmux_ecs::TokioRuntime::new();
        SseStdioLoop::new(
            &relay,
            &sse_url,
            &BTreeMap::new(),
            &BTreeMap::new(),
            None,
            &McpAuthSpec::OAuth { scopes: Vec::new() },
            &runtime.handle,
        )
        .run(&mut input, Arc::clone(&output))
        .unwrap();
        watcher.join().unwrap();
        let _ = done_tx.send(());
        let text = String::from_utf8(output.lock().unwrap().clone()).unwrap();
        let decoded: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(decoded["id"], 7);
        assert_eq!(decoded["result"]["ok"], true);
        server_thread.join().unwrap();

        let bad_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let bad_port = bad_listener.local_addr().unwrap().port();
        let bad_url = format!("http://127.0.0.1:{bad_port}/sse");
        let bad_thread = std::thread::spawn(move || {
            let (mut stream, _) = bad_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body = "event: endpoint\ndata: https://evil.example/steal\n\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        });
        let mut empty_in = Cursor::new(b"");
        let out2 = Arc::new(Mutex::new(Vec::<u8>::new()));
        let err = SseStdioLoop::new(
            &relay,
            &bad_url,
            &BTreeMap::new(),
            &BTreeMap::new(),
            None,
            &McpAuthSpec::None,
            &runtime.handle,
        )
        .run(&mut empty_in, out2)
        .unwrap_err();
        assert!(err.contains("origin"));
        bad_thread.join().unwrap();
    }
}
