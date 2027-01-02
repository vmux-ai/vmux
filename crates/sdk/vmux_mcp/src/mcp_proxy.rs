use std::error::Error;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use vmux_ecs::AsyncRuntime;
use vmux_http::client::{Client, ClientConfig, RedirectPolicy};
use vmux_profile::{Paths, Profile};

use crate::mcp_config::{ResolvedServer, ServerSpec};
use crate::mcp_oauth::{McpOauthError, OauthFlow};
use crate::proxy::StdioRelay;

use relay::ProxyHeaderBuilder;
pub(crate) use relay::{
    BuiltProxyHeaders, EnvValue, HeaderBuildRequest, HttpRelay, HttpRelayPost, McpEnvConfig,
    ProcessMcpEnv, RelayResponseFrames,
};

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

impl Error for McpProxyError {}

impl From<McpOauthError> for McpProxyError {
    fn from(error: McpOauthError) -> Self {
        Self::Oauth(error)
    }
}

pub struct Proxy {
    server: ResolvedServer,
    pub(crate) relay: HttpRelay,
    workspace_root: Option<PathBuf>,
    runtime: AsyncRuntime,
}

impl TryFrom<(ResolvedServer, Profile, Paths, Option<PathBuf>)> for Proxy {
    type Error = McpProxyError;

    fn try_from(
        (server, profile, paths, workspace_root): (ResolvedServer, Profile, Paths, Option<PathBuf>),
    ) -> Result<Self, Self::Error> {
        let client = Client::try_from(ClientConfig {
            timeout: Duration::from_secs(120),
            redirect: RedirectPolicy::None,
            ..Default::default()
        })
        .map_err(|error| McpProxyError::HttpClient(error.to_string()))?;
        let oauth = if crate::mcp_config::ServerOauthConfig::try_from(&server.spec).is_ok() {
            Some(OauthFlow::try_from((profile, paths))?)
        } else {
            None
        };
        let relay = HttpRelay::from((ProxyHeaderBuilder::from((server.id.clone(), oauth)), client));
        Ok(Self {
            server,
            relay,
            workspace_root,
            runtime: AsyncRuntime::new(),
        })
    }
}

pub(crate) struct ProxyStdioOutcome;

impl TryFrom<Proxy> for ProxyStdioOutcome {
    type Error = McpProxyError;

    fn try_from(proxy: Proxy) -> Result<Self, Self::Error> {
        if !proxy.server.enabled {
            return Err(McpProxyError::ServerDisabled(proxy.server.id));
        }
        if !proxy.server.trusted {
            return Err(McpProxyError::ServerUntrusted(proxy.server.id));
        }
        match proxy.server.spec {
            ServerSpec::Stdio {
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
                    .map(|path| match (&proxy.workspace_root, path.is_absolute()) {
                        (Some(root), false) => root.join(path),
                        _ => path,
                    });
                <()>::try_from(StdioRelay {
                    command,
                    args,
                    env,
                    cwd,
                    runtime: proxy.runtime.handle.clone(),
                })
                .map_err(McpProxyError::Relay)?;
                Ok(Self)
            }
            spec => {
                <()>::try_from(stdio::RemoteStdioLoop {
                    relay: &proxy.relay,
                    spec: &spec,
                    runtime: &proxy.runtime.handle,
                })
                .map_err(McpProxyError::Relay)?;
                Ok(Self)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::{self, BufRead, BufReader, Cursor, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread;
    use std::time::Instant;

    use serde_json::{Value, json};
    use vmux_profile::mcp_credentials::{McpOauthCredentials, McpTokenExpiry};

    use super::stdio::{HttpStdioDone, HttpStdioLoop, SseStdioDone, SseStdioLoop};
    use super::*;
    use crate::mcp_config::AuthSpec;

    #[test]
    fn http_proxy_refreshes_oauth_token_on_401_and_decodes_sse_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let server_thread = thread::spawn(move || {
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
        let oauth = OauthFlow::for_loopback_test(dir.path().to_path_buf(), "test".into());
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
                    expires_at: McpTokenExpiry::from(Some(3600)).0,
                    scope: "read write".into(),
                    resource: url.clone(),
                },
            )
            .unwrap();

        let relay = HttpRelay::from((
            ProxyHeaderBuilder::from(("linear-vmx".into(), Some(oauth))),
            Client::try_from(ClientConfig::default()).unwrap(),
        ));
        let mut input = Cursor::new(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n");
        let mut output = Vec::new();
        let http_loop = HttpStdioLoop {
            relay: &relay,
            url: &url,
            headers: &BTreeMap::new(),
            header_env: &BTreeMap::new(),
            bearer_env: None,
            auth: &AuthSpec::OAuth {
                scopes: vec!["read".into()],
            },
        };
        HttpStdioDone::try_from((
            &http_loop,
            &mut input as &mut dyn BufRead,
            &mut output as &mut dyn Write,
        ))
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

    struct SharedWriter(Arc<Mutex<Vec<u8>>>);

    impl Write for SharedWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct DelayedEofReader {
        data: Cursor<Vec<u8>>,
        wait_on_eof: Option<mpsc::Receiver<()>>,
    }

    impl Read for DelayedEofReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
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
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let (eof_tx, eof_rx) = mpsc::channel::<()>();
        let server_thread = thread::spawn(move || {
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
        let oauth = OauthFlow::for_loopback_test(dir.path().to_path_buf(), "test".into());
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
                    expires_at: McpTokenExpiry::from(Some(3600)).0,
                    scope: String::new(),
                    resource: sse_url.clone(),
                },
            )
            .unwrap();

        let relay = HttpRelay::from((
            ProxyHeaderBuilder::from(("sse-srv".into(), Some(oauth))),
            Client::try_from(ClientConfig::default()).unwrap(),
        ));
        let output = Arc::new(Mutex::new(Vec::<u8>::new()));
        let watcher_out = Arc::clone(&output);
        let watcher = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(2);
            while watcher_out.lock().unwrap().is_empty() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            let _ = eof_tx.send(());
        });
        let mut input = BufReader::new(DelayedEofReader {
            data: Cursor::new(b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n".to_vec()),
            wait_on_eof: Some(eof_rx),
        });
        let runtime = vmux_ecs::AsyncRuntime::new();
        let sse_loop = SseStdioLoop {
            relay: &relay,
            url: &sse_url,
            headers: &BTreeMap::new(),
            header_env: &BTreeMap::new(),
            bearer_env: None,
            auth: &AuthSpec::OAuth { scopes: Vec::new() },
            runtime: &runtime.handle,
        };
        SseStdioDone::try_from((
            &sse_loop,
            &mut input as &mut dyn BufRead,
            SharedWriter(Arc::clone(&output)),
        ))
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
        let bad_thread = thread::spawn(move || {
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
        let bad_loop = SseStdioLoop {
            relay: &relay,
            url: &bad_url,
            headers: &BTreeMap::new(),
            header_env: &BTreeMap::new(),
            bearer_env: None,
            auth: &AuthSpec::None,
            runtime: &runtime.handle,
        };
        let err = SseStdioDone::try_from((
            &bad_loop,
            &mut empty_in as &mut dyn BufRead,
            SharedWriter(out2),
        ))
        .unwrap_err();
        assert!(err.contains("origin"));
        bad_thread.join().unwrap();
    }
}
