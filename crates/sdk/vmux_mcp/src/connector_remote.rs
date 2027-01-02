use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;
use vmux_http::client::{
    BoundedResponse, Client, ClientConfig, ClientRequest, ClientResponse, RedirectPolicy,
};
use vmux_http::{HeaderName, HeaderValue, Method};
use vmux_profile::mcp_credentials::{
    McpCredentialRead, McpCredentialRefresh, McpCredentialWrite, McpCredentialsLoaded,
    McpCredentialsStored, McpOauthCredentials, McpResourceAuthorized, McpTokenExpiringSoon,
    McpTokenExpiry,
};
use vmux_profile::{McpCredentials, Paths, StateDirectory};

use crate::mcp_config::ServerSpec;
use crate::proxy::McpConfigLoader;

pub(crate) struct ConnectorRemote {
    pub(crate) id: String,
    pub(crate) credentials: McpCredentials,
}

pub(crate) struct ConnectorToolList(pub(crate) Value);

impl TryFrom<ConnectorRemote> for ConnectorToolList {
    type Error = String;

    fn try_from(remote: ConnectorRemote) -> Result<Self, Self::Error> {
        let mut rpc = ConnectorRpcSession::try_from(&remote)?;
        let mut tools = Vec::new();
        let mut cursor = None;
        let mut seen = BTreeSet::new();
        for _ in 0..64 {
            let params = match &cursor {
                Some(cursor) => json!({"cursor": cursor}),
                None => json!({}),
            };
            let result = ConnectorRpcReply::try_from((&mut rpc, "tools/list", params))?.0;
            let entries = result
                .get("tools")
                .and_then(Value::as_array)
                .ok_or_else(|| "Connector returned an invalid tool list".to_string())?;
            tools.extend(entries.iter().cloned());
            let Some(next) = result.get("nextCursor").and_then(Value::as_str) else {
                return Ok(Self(json!({"tools": tools})));
            };
            if !seen.insert(next.to_string()) {
                return Err("Connector repeated a tool cursor".to_string());
            }
            cursor = Some(next.to_string());
        }
        Err("Connector tool list exceeded the page limit".to_string())
    }
}

pub(crate) struct ConnectorToolCall<'a> {
    pub(crate) remote: ConnectorRemote,
    pub(crate) name: &'a str,
    pub(crate) arguments: Value,
}

pub(crate) struct ConnectorToolOutput(pub(crate) Value);

impl TryFrom<ConnectorToolCall<'_>> for ConnectorToolOutput {
    type Error = String;

    fn try_from(call: ConnectorToolCall<'_>) -> Result<Self, Self::Error> {
        let mut rpc = ConnectorRpcSession::try_from(&call.remote)?;
        let result = ConnectorRpcReply::try_from((
            &mut rpc,
            "tools/call",
            json!({"name": call.name, "arguments": call.arguments}),
        ))?
        .0;
        Ok(Self(result))
    }
}

struct ConnectorAuth {
    id: String,
    credentials: McpCredentials,
    client: Client,
}

struct LoadedConnectorEndpoint {
    url: String,
    oauth: McpOauthCredentials,
}

impl TryFrom<&ConnectorAuth> for LoadedConnectorEndpoint {
    type Error = String;

    fn try_from(auth: &ConnectorAuth) -> Result<Self, Self::Error> {
        let paths = Paths::from(());
        let crate::proxy::ResolvedConfigServers(servers, _) =
            crate::proxy::ResolvedConfigServers::try_from(&McpConfigLoader {
                config_dir: paths.config.clone(),
                profile_dir: PathBuf::from(StateDirectory(&paths)),
                cwd: None,
            })?;
        let server = servers
            .into_iter()
            .find(|candidate| candidate.id == auth.id && candidate.enabled)
            .ok_or_else(|| format!("Connector {} is disconnected", auth.id))?;
        let url = match server.spec {
            ServerSpec::Http { url, .. } | ServerSpec::Sse { url, .. } => url,
            ServerSpec::Stdio { .. } => {
                return Err("Connector requires an HTTP endpoint".to_string());
            }
        };
        let oauth = McpCredentialsLoaded::try_from((&auth.credentials.storage, auth.id.as_str()))
            .map_err(|error| error.to_string())?
            .0
            .ok_or_else(|| format!("Sign in to {} in Connectors", auth.id))?;
        if !McpResourceAuthorized::from((&oauth, url.as_str())).0 {
            return Err("Connector credentials do not authorize this endpoint".to_string());
        }
        Ok(Self { url, oauth })
    }
}

struct ResolvedConnectorAuth {
    url: String,
    token: String,
}

impl TryFrom<&ConnectorAuth> for ResolvedConnectorAuth {
    type Error = String;

    fn try_from(auth: &ConnectorAuth) -> Result<Self, Self::Error> {
        let loaded = McpCredentialRead::try_from((&auth.credentials.access, || {
            LoadedConnectorEndpoint::try_from(auth)
        }))
        .map_err(|error| error.to_string())?
        .0;
        let url = loaded.url;
        let current = loaded.oauth;
        let token = if !McpTokenExpiringSoon::from(&current).0 && !current.access_token.is_empty() {
            current.access_token
        } else {
            McpCredentialRefresh::try_from((&auth.credentials.access, || {
                let latest = McpCredentialRead::try_from((&auth.credentials.access, || {
                    LoadedConnectorEndpoint::try_from(auth)
                }))
                .map_err(|error| error.to_string())?
                .0
                .oauth;
                if !McpTokenExpiringSoon::from(&latest).0 && !latest.access_token.is_empty() {
                    return Ok(latest.access_token);
                }
                let prior = latest.clone();
                let refresh = ConnectorOauthRefresh {
                    id: auth.id.clone(),
                    client: auth.client.clone(),
                };
                let refreshed = RefreshedConnectorOauth::try_from((&refresh, latest))?.0;
                McpCredentialWrite::try_from((
                    &auth.credentials.access,
                    || -> Result<String, String> {
                        let stored = LoadedConnectorEndpoint::try_from(auth)?.oauth;
                        if stored != prior && !stored.access_token.is_empty() {
                            return Ok(stored.access_token);
                        }
                        let _ = McpCredentialsStored::try_from((
                            &auth.credentials.storage,
                            auth.id.as_str(),
                            &refreshed,
                        ))
                        .map_err(|error| error.to_string())?;
                        Ok(refreshed.access_token)
                    },
                ))
                .map(|written| written.0)
                .map_err(|error| error.to_string())
            }))
            .map_err(|error| error.to_string())?
            .0
        };
        Ok(Self { url, token })
    }
}

struct ConnectorOauthRefresh {
    id: String,
    client: Client,
}

struct RefreshedConnectorOauth(McpOauthCredentials);

impl TryFrom<(&ConnectorOauthRefresh, McpOauthCredentials)> for RefreshedConnectorOauth {
    type Error = String;

    fn try_from(
        (refresher, mut oauth): (&ConnectorOauthRefresh, McpOauthCredentials),
    ) -> Result<Self, Self::Error> {
        let refresh = oauth
            .refresh_token
            .as_ref()
            .ok_or_else(|| format!("Sign in to {} again in Connectors", refresher.id))?;
        let endpoint = Url::parse(&oauth.token_endpoint).map_err(|error| error.to_string())?;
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
        let req = ClientRequest::try_from((
            ClientRequest::from((Method::POST, endpoint)),
            "Accept",
            "application/json",
        ))
        .map_err(|error| error.to_string())?;
        let req = ClientRequest::from((req, form.as_slice()));
        let response = ClientResponse::try_from((&refresher.client, req))
            .map_err(|error| error.to_string())?;
        if !response.status.is_success() {
            return Err(format!("Sign in to {} again in Connectors", refresher.id));
        }
        let body = Vec::<u8>::try_from(BoundedResponse(
            response,
            1024 * 1024,
            "OAuth refresh response",
        ))
        .map_err(|error| error.to_string())?;
        let token: RefreshToken =
            serde_json::from_slice(&body).map_err(|error| error.to_string())?;
        if token.access_token.is_empty() {
            return Err("OAuth server returned an empty token".to_string());
        }
        oauth.access_token = token.access_token;
        oauth.expires_at = McpTokenExpiry::from(token.expires_in).0;
        if let Some(refresh) = token.refresh_token {
            oauth.refresh_token = Some(refresh);
        }
        Ok(Self(oauth))
    }
}

struct ConnectorRpcSession {
    client: Client,
    url: String,
    token: String,
    session: Option<String>,
    sequence: u64,
}

impl TryFrom<&ConnectorRemote> for ConnectorRpcSession {
    type Error = String;

    fn try_from(remote: &ConnectorRemote) -> Result<Self, Self::Error> {
        let client = Client::try_from(ClientConfig {
            timeout: Duration::from_secs(30),
            redirect: RedirectPolicy::None,
            user_agent: Some("Vmux".into()),
            ..Default::default()
        })
        .map_err(|error| error.to_string())?;
        let auth = ConnectorAuth {
            id: remote.id.clone(),
            credentials: remote.credentials.clone(),
            client: client.clone(),
        };
        let resolved = ResolvedConnectorAuth::try_from(&auth)?;
        let mut rpc = Self {
            client,
            url: resolved.url,
            token: resolved.token,
            session: None,
            sequence: 0,
        };
        let initialized = ConnectorRpcReply::try_from((
            &mut rpc,
            "initialize",
            json!({"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "vmux", "version": env!("CARGO_PKG_VERSION")}}),
        ))?
        .0;
        if initialized.get("protocolVersion").and_then(Value::as_str) != Some("2025-03-26") {
            return Err("Connector negotiated an unsupported MCP version".to_string());
        }
        let response = ConnectorHttpResponse::try_from((
            &rpc,
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        ))?
        .0;
        if !response.status.is_success() {
            return Err(format!(
                "Connector initialization failed ({})",
                response.status
            ));
        }
        Ok(rpc)
    }
}

struct ConnectorHttpResponse(ClientResponse);

impl TryFrom<(&ConnectorRpcSession, &Value)> for ConnectorHttpResponse {
    type Error = String;

    fn try_from((rpc, body): (&ConnectorRpcSession, &Value)) -> Result<Self, Self::Error> {
        let parsed = Url::parse(&rpc.url).map_err(|error| error.to_string())?;
        let payload = serde_json::to_vec(body).map_err(|error| error.to_string())?;
        let request = ClientRequest::try_from((
            ClientRequest::from((Method::POST, parsed)),
            rpc.token.as_str(),
        ))
        .map_err(|error| error.to_string())?;
        let request =
            ClientRequest::try_from((request, "Accept", "application/json, text/event-stream"))
                .map_err(|error| error.to_string())?;
        let request = ClientRequest::try_from((request, "MCP-Protocol-Version", "2025-03-26"))
            .map_err(|error| error.to_string())?;
        let request = ClientRequest::from((
            request,
            HeaderName::from_static("content-type"),
            HeaderValue::from_static("application/json"),
        ));
        let mut request = ClientRequest::from((request, payload));
        if let Some(session) = rpc.session.as_deref() {
            request = ClientRequest::try_from((request, "Mcp-Session-Id", session))
                .map_err(|error| error.to_string())?;
        }
        ClientResponse::try_from((&rpc.client, request))
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

struct ConnectorRpcReply(Value);

impl TryFrom<(&mut ConnectorRpcSession, &str, Value)> for ConnectorRpcReply {
    type Error = String;

    fn try_from(
        (rpc, method, params): (&mut ConnectorRpcSession, &str, Value),
    ) -> Result<Self, Self::Error> {
        rpc.sequence += 1;
        let id = rpc.sequence;
        let response = ConnectorHttpResponse::try_from((
            &*rpc,
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        ))?
        .0;
        if !response.status.is_success() {
            return Err(format!("Connector request failed ({})", response.status));
        }
        if let Some(header) = response.headers.get("Mcp-Session-Id") {
            rpc.session = Some(
                header
                    .to_str()
                    .map_err(|error| error.to_string())?
                    .to_string(),
            );
        }
        let streaming = response
            .headers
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
        let value =
            ParsedConnectorResponse::try_from((ConnectorRpcParser { streaming, id }, response))?.0;
        Ok(Self(value))
    }
}

struct ConnectorRpcParser {
    streaming: bool,
    id: u64,
}

#[derive(Debug)]
struct ParsedConnectorResponse(Value);

impl<R: Read> TryFrom<(ConnectorRpcParser, R)> for ParsedConnectorResponse {
    type Error = String;

    fn try_from((parser, reader): (ConnectorRpcParser, R)) -> Result<Self, Self::Error> {
        let mut reader = BufReader::new(Read::take(reader, 8 * 1024 * 1024 + 1));
        let response: Value = if !parser.streaming {
            let mut body = String::new();
            Read::read_to_string(&mut reader, &mut body).map_err(|error| error.to_string())?;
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
                        if candidate.get("id") == Some(&json!(parser.id)) {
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
            || response.get("id") != Some(&json!(parser.id))
        {
            return Err("Connector returned a mismatched response".to_string());
        }
        if let Some(error) = response.get("error") {
            return Err(error.to_string());
        }
        let result = response
            .get("result")
            .cloned()
            .ok_or_else(|| "Connector response has no result".to_string())?;
        Ok(Self(result))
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
    use std::thread;

    #[test]
    fn remote_returns_the_matching_sse_result_without_waiting_for_the_stream_to_close() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let (release, wait) = mpsc::channel();
        let server = thread::spawn(move || {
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
            Read::read_exact(&mut reader, &mut body).unwrap();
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
        let client = Client::try_from(ClientConfig {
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
        let result = ConnectorRpcReply::try_from((
            &mut rpc,
            "tools/call",
            json!({"name": "get_me", "arguments": {}}),
        ))
        .unwrap()
        .0;
        assert_eq!(result["content"][0]["text"], "fixture-account");
        assert_eq!(rpc.session.as_deref(), Some("fixture-session"));
        release.send(()).unwrap();
        server.join().unwrap();
    }

    #[test]
    fn remote_rejects_mismatched_responses_and_preserves_tool_errors() {
        let mismatched = br#"{"jsonrpc":"2.0","id":2,"result":{}}"#;
        assert!(
            ParsedConnectorResponse::try_from((
                ConnectorRpcParser {
                    streaming: false,
                    id: 1,
                },
                mismatched.as_slice(),
            ))
            .is_err()
        );
        let failed =
            br#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"unknown tool"}}"#;
        assert!(
            ParsedConnectorResponse::try_from((
                ConnectorRpcParser {
                    streaming: false,
                    id: 1,
                },
                failed.as_slice(),
            ))
            .unwrap_err()
            .contains("unknown tool")
        );
        let tool_error = br#"{"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":[{"type":"text","text":"permission denied"}]}}"#;
        let result = ParsedConnectorResponse::try_from((
            ConnectorRpcParser {
                streaming: false,
                id: 1,
            },
            tool_error.as_slice(),
        ))
        .unwrap()
        .0;
        assert_eq!(result["isError"], true);
        assert_eq!(result["content"][0]["text"], "permission denied");
    }
}
