use std::io::{BufRead, BufReader};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use vmux_ecs::profile::McpCredentials;
use vmux_http::client::{
    HttpClient, HttpClientConfig, HttpClientRequest, HttpClientResponse, RedirectPolicy,
};

pub(crate) struct ConnectorRemote {
    id: String,
    credentials: McpCredentials,
}

impl ConnectorRemote {
    pub(crate) fn new(id: String, credentials: McpCredentials) -> Self {
        Self { id, credentials }
    }

    pub(crate) fn list_tools(&self) -> Result<Value, String> {
        let mut rpc = self.connect()?;
        let mut tools = Vec::new();
        let mut cursor = None;
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..64 {
            let params = match &cursor {
                Some(cursor) => json!({"cursor": cursor}),
                None => json!({}),
            };
            let result = rpc.request("tools/list", params)?;
            let entries = result
                .get("tools")
                .and_then(Value::as_array)
                .ok_or_else(|| "Connector returned an invalid tool list".to_string())?;
            tools.extend(entries.iter().cloned());
            let Some(next) = result.get("nextCursor").and_then(Value::as_str) else {
                return Ok(json!({"tools": tools}));
            };
            if !seen.insert(next.to_string()) {
                return Err("Connector repeated a tool cursor".to_string());
            }
            cursor = Some(next.to_string());
        }
        Err("Connector tool list exceeded the page limit".to_string())
    }

    pub(crate) fn call_tool(&self, name: &str, arguments: Value) -> Result<Value, String> {
        let mut rpc = self.connect()?;
        rpc.request("tools/call", json!({"name": name, "arguments": arguments}))
    }

    fn connect(&self) -> Result<ConnectorRpcSession, String> {
        let client = HttpClient::new(HttpClientConfig {
            timeout: Duration::from_secs(30),
            redirect: RedirectPolicy::None,
            user_agent: Some("Vmux".into()),
            ..Default::default()
        })
        .map_err(|error| error.to_string())?;
        let auth = ConnectorAuth {
            id: self.id.clone(),
            credentials: self.credentials.clone(),
            client: client.clone(),
        };
        let (url, token) = auth.resolve_endpoint_and_token()?;
        let mut rpc = ConnectorRpcSession {
            client,
            url,
            token,
            session: None,
            sequence: 0,
        };
        rpc.initialize()?;
        Ok(rpc)
    }
}

struct ConnectorAuth {
    id: String,
    credentials: McpCredentials,
    client: HttpClient,
}

impl ConnectorAuth {
    fn resolve_endpoint_and_token(&self) -> Result<(String, String), String> {
        let (url, current) = self
            .credentials
            .access
            .read(|| self.load_current())
            .map_err(|error| error.to_string())?;
        let token = if !current.expires_soon() && !current.access_token.is_empty() {
            current.access_token
        } else {
            self.credentials
                .access
                .refresh(|| {
                    let (_, mut latest) = self
                        .credentials
                        .access
                        .read(|| self.load_current())
                        .map_err(|error| error.to_string())?;
                    if !latest.expires_soon() && !latest.access_token.is_empty() {
                        return Ok(latest.access_token);
                    }
                    let prior = latest.clone();
                    ConnectorOauthRefresh {
                        id: self.id.clone(),
                        client: self.client.clone(),
                    }
                    .refresh(&mut latest)?;
                    self.credentials
                        .access
                        .write(|| -> Result<String, String> {
                            let (_, stored) = self.load_current()?;
                            if stored != prior && !stored.access_token.is_empty() {
                                return Ok(stored.access_token);
                            }
                            self.credentials
                                .storage
                                .store(&self.id, &latest)
                                .map_err(|error| error.to_string())?;
                            Ok(latest.access_token)
                        })
                        .map_err(|error| error.to_string())
                })
                .map_err(|error| error.to_string())?
        };
        Ok((url, token))
    }

    fn load_current(
        &self,
    ) -> Result<
        (
            String,
            vmux_ecs::profile::mcp_credentials::McpOauthCredentials,
        ),
        String,
    > {
        let paths = vmux_profile::ProfilePaths::current();
        let (servers, _) = crate::proxy::McpConfigLoader {
            config_dir: paths.config(),
            profile_dir: paths.profile(),
            cwd: None,
        }
        .resolve_servers()?;
        let server = servers
            .into_iter()
            .find(|candidate| candidate.id == self.id && candidate.enabled)
            .ok_or_else(|| format!("Connector {} is disconnected", self.id))?;
        let url = match server.spec {
            crate::mcp_config::McpServerSpec::Http { url, .. }
            | crate::mcp_config::McpServerSpec::Sse { url, .. } => url,
            crate::mcp_config::McpServerSpec::Stdio { .. } => {
                return Err("Connector requires an HTTP endpoint".to_string());
            }
        };
        let oauth = self
            .credentials
            .storage
            .load(&self.id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("Sign in to {} in Connectors", self.id))?;
        if !oauth.authorizes(&url) {
            return Err("Connector credentials do not authorize this endpoint".to_string());
        }
        Ok((url, oauth))
    }
}

struct ConnectorOauthRefresh {
    id: String,
    client: HttpClient,
}

impl ConnectorOauthRefresh {
    fn refresh(
        &self,
        oauth: &mut vmux_ecs::profile::mcp_credentials::McpOauthCredentials,
    ) -> Result<(), String> {
        let refresh = oauth
            .refresh_token
            .as_ref()
            .ok_or_else(|| format!("Sign in to {} again in Connectors", self.id))?;
        let endpoint = url::Url::parse(&oauth.token_endpoint).map_err(|error| error.to_string())?;
        if endpoint.scheme() != "https" {
            return Err("OAuth token endpoint must use https".to_string());
        }
        let mut form = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
            ("client_id", &oauth.client_id),
        ];
        if let Some(secret) = &oauth.client_secret {
            form.push(("client_secret", secret));
        }
        let req = HttpClientRequest::post(endpoint)
            .header_str("Accept", "application/json")
            .map_err(|error| error.to_string())?
            .form(&form);
        let response = self.client.send(req).map_err(|error| error.to_string())?;
        if !response.status().is_success() {
            return Err(format!("Sign in to {} again in Connectors", self.id));
        }
        let body = response
            .read_bounded(1024 * 1024, "OAuth refresh response")
            .map_err(|error| error.to_string())?;
        let token: RefreshToken =
            serde_json::from_slice(&body).map_err(|error| error.to_string())?;
        if token.access_token.is_empty() {
            return Err("OAuth server returned an empty token".to_string());
        }
        oauth.access_token = token.access_token;
        oauth.expires_at =
            vmux_ecs::profile::mcp_credentials::McpOauthCredentials::expires_at(token.expires_in);
        if let Some(refresh) = token.refresh_token {
            oauth.refresh_token = Some(refresh);
        }
        Ok(())
    }
}

struct ConnectorRpcSession {
    client: HttpClient,
    url: String,
    token: String,
    session: Option<String>,
    sequence: u64,
}

impl ConnectorRpcSession {
    fn initialize(&mut self) -> Result<(), String> {
        let initialized = self.request(
            "initialize",
            json!({"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "vmux", "version": env!("CARGO_PKG_VERSION")}}),
        )?;
        if initialized.get("protocolVersion").and_then(Value::as_str) != Some("2025-03-26") {
            return Err("Connector negotiated an unsupported MCP version".to_string());
        }
        let response =
            self.post(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        if !response.status().is_success() {
            return Err(format!(
                "Connector initialization failed ({})",
                response.status()
            ));
        }
        Ok(())
    }

    fn post(&self, body: &Value) -> Result<HttpClientResponse, String> {
        let parsed = url::Url::parse(&self.url).map_err(|error| error.to_string())?;
        let mut request = HttpClientRequest::post(parsed)
            .bearer_auth(&self.token)
            .map_err(|error| error.to_string())?
            .header_str("Accept", "application/json, text/event-stream")
            .map_err(|error| error.to_string())?
            .header_str("MCP-Protocol-Version", "2025-03-26")
            .map_err(|error| error.to_string())?
            .json(body)
            .map_err(|error| error.to_string())?;
        if let Some(session) = self.session.as_deref() {
            request = request
                .header_str("Mcp-Session-Id", session)
                .map_err(|error| error.to_string())?;
        }
        self.client.send(request).map_err(|error| error.to_string())
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.sequence += 1;
        let id = self.sequence;
        let response =
            self.post(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        if !response.status().is_success() {
            return Err(format!("Connector request failed ({})", response.status()));
        }
        if let Some(header) = response.headers().get("Mcp-Session-Id") {
            self.session = Some(
                header
                    .to_str()
                    .map_err(|error| error.to_string())?
                    .to_string(),
            );
        }
        let streaming = response
            .headers()
            .get("Content-Type")
            .and_then(|header| header.to_str().ok())
            .is_some_and(|content| {
                content
                    .split(';')
                    .next()
                    .unwrap_or(content)
                    .trim()
                    .eq_ignore_ascii_case("text/event-stream")
            });
        ConnectorRpcParser { streaming, id }.parse_response(response)
    }
}

struct ConnectorRpcParser {
    streaming: bool,
    id: u64,
}

impl ConnectorRpcParser {
    fn parse_response(&self, reader: impl std::io::Read) -> Result<Value, String> {
        let mut reader = BufReader::new(std::io::Read::take(reader, 8 * 1024 * 1024 + 1));
        let response: Value = if !self.streaming {
            let mut body = String::new();
            std::io::Read::read_to_string(&mut reader, &mut body)
                .map_err(|error| error.to_string())?;
            if body.len() > 8 * 1024 * 1024 {
                return Err("Connector response is too large".to_string());
            }
            serde_json::from_str(&body).map_err(|error| error.to_string())?
        } else {
            let mut data = String::new();
            let mut length = 0;
            let mut matched = None;
            loop {
                let mut line = String::new();
                let read = reader
                    .read_line(&mut line)
                    .map_err(|error| error.to_string())?;
                length += read;
                if length > 8 * 1024 * 1024 {
                    return Err("Connector response is too large".to_string());
                }
                if line.trim_end_matches(['\r', '\n']).is_empty() {
                    if !data.is_empty() {
                        let candidate: Value =
                            serde_json::from_str(&data).map_err(|error| error.to_string())?;
                        if candidate.get("id") == Some(&json!(self.id)) {
                            matched = Some(candidate);
                            break;
                        }
                        data.clear();
                    }
                } else if let Some(line) = line.strip_prefix("data:") {
                    if !data.is_empty() {
                        data.push('\n');
                    }
                    data.push_str(
                        line.strip_prefix(' ')
                            .unwrap_or(line)
                            .trim_end_matches(['\r', '\n']),
                    );
                }
                if read == 0 {
                    break;
                }
            }
            matched.ok_or_else(|| "Connector returned no matching response".to_string())?
        };
        if response.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
            || response.get("id") != Some(&json!(self.id))
        {
            return Err("Connector returned a mismatched response".to_string());
        }
        if let Some(error) = response.get("error") {
            return Err(error.to_string());
        }
        response
            .get("result")
            .cloned()
            .ok_or_else(|| "Connector response has no result".to_string())
    }
}

#[derive(Deserialize)]
struct RefreshToken {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::mpsc;

    #[test]
    fn remote_returns_the_matching_sse_result_without_waiting_for_the_stream_to_close() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let (release, wait) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut content_length = 0;
            let mut authenticated = false;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let lower = line.to_ascii_lowercase();
                if let Some(value) = lower.strip_prefix("content-length:") {
                    content_length = value.trim().parse::<usize>().unwrap();
                }
                if lower.starts_with("authorization:") {
                    authenticated = line.contains("fixture-token");
                }
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0; content_length];
            std::io::Read::read_exact(&mut reader, &mut body).unwrap();
            assert!(authenticated);
            let request: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(request["method"], "tools/call");
            assert_eq!(
                request["params"],
                json!({"name": "get_me", "arguments": {}})
            );
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nMcp-Session-Id: fixture-session\r\nConnection: close\r\n\r\n").unwrap();
            stream
                .write_all(
                    b"data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\r\n\r\n",
                )
                .unwrap();
            let result = json!({"jsonrpc": "2.0", "id": request["id"], "result": {"content": [{"type": "text", "text": "fixture-account"}]}});
            write!(stream, "event: message\r\ndata: {result}\r\n\r\n").unwrap();
            stream.flush().unwrap();
            wait.recv_timeout(Duration::from_secs(2)).unwrap();
        });
        let client = HttpClient::new(HttpClientConfig {
            timeout: Duration::from_secs(3),
            ..Default::default()
        })
        .unwrap();
        let mut rpc = ConnectorRpcSession {
            client,
            url,
            token: "fixture-token".into(),
            session: None,
            sequence: 0,
        };
        let result = rpc
            .request("tools/call", json!({"name": "get_me", "arguments": {}}))
            .unwrap();
        assert_eq!(result["content"][0]["text"], "fixture-account");
        assert_eq!(rpc.session.as_deref(), Some("fixture-session"));
        release.send(()).unwrap();
        server.join().unwrap();
    }

    #[test]
    fn remote_rejects_mismatched_responses_and_preserves_tool_errors() {
        let parser = ConnectorRpcParser {
            streaming: false,
            id: 1,
        };
        let mismatched = br#"{"jsonrpc":"2.0","id":2,"result":{}}"#;
        assert!(parser.parse_response(mismatched.as_slice()).is_err());
        let failed =
            br#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"unknown tool"}}"#;
        assert!(
            parser
                .parse_response(failed.as_slice())
                .unwrap_err()
                .contains("unknown tool")
        );
        let tool_error = br#"{"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":[{"type":"text","text":"permission denied"}]}}"#;
        let result = parser.parse_response(tool_error.as_slice()).unwrap();
        assert_eq!(result["isError"], true);
        assert_eq!(result["content"][0]["text"], "permission denied");
    }
}
