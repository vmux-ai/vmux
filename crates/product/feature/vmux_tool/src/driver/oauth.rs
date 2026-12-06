use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bevy::prelude::Component;
use reqwest::blocking::{Client, Response};
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use url::Url;
use vmux_profile::mcp_credentials::McpOauthCredentials;

#[derive(Component, Clone)]
pub(crate) struct OauthTransport {
    client: Client,
    #[cfg(test)]
    pub(crate) allow_loopback_http: bool,
}

#[derive(Component, Clone, Deserialize)]
pub(crate) struct ProtectedResource {
    pub(crate) authorization_servers: Vec<String>,
}

#[derive(Component, Clone, Deserialize)]
pub(crate) struct AuthorizationServer {
    pub(crate) authorization_endpoint: String,
    pub(crate) token_endpoint: String,
    pub(crate) registration_endpoint: Option<String>,
}

#[derive(Serialize)]
struct RegistrationRequest<'a> {
    client_name: &'static str,
    redirect_uris: [&'a str; 1],
    grant_types: [&'static str; 2],
    response_types: [&'static str; 1],
    token_endpoint_auth_method: &'static str,
}

#[derive(Component, Clone, Deserialize)]
pub(crate) struct ClientRegistration {
    pub(crate) client_id: String,
    pub(crate) client_secret: Option<String>,
}

#[derive(Component, Clone, Deserialize)]
pub(crate) struct TokenResponse {
    pub(crate) access_token: String,
    pub(crate) refresh_token: Option<String>,
    pub(crate) expires_in: Option<u64>,
    pub(crate) scope: Option<String>,
}

#[derive(Component)]
pub(crate) struct OauthCallback {
    listener: TcpListener,
    pub(crate) redirect: String,
}

struct OauthCallbackDriver;

impl OauthCallbackDriver {
    fn bind() -> Result<(TcpListener, String), String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|error| format!("failed to bind OAuth callback: {error}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        Ok((listener, format!("http://127.0.0.1:{port}/callback")))
    }

    fn try_clone(listener: &TcpListener) -> Result<TcpListener, String> {
        listener.try_clone().map_err(|error| error.to_string())
    }

    fn accept_once(listener: &TcpListener) -> Result<Option<TcpStream>, String> {
        match listener.accept() {
            Ok((stream, _)) => Ok(Some(stream)),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(format!("OAuth callback failed: {error}")),
        }
    }

    fn read_request_line(
        stream: &mut TcpStream,
        read_timeout: Duration,
        max_request_line_bytes: u64,
    ) -> Result<Option<String>, String> {
        stream
            .set_nonblocking(false)
            .map_err(|error| error.to_string())?;
        stream
            .set_read_timeout(Some(read_timeout))
            .map_err(|error| error.to_string())?;
        let mut request = String::new();
        let length = BufReader::new(&mut *stream)
            .take(max_request_line_bytes + 1)
            .read_line(&mut request)
            .map_err(|error| format!("failed to read OAuth callback: {error}"))?;
        if length == 0 {
            return Ok(None);
        }
        if length as u64 > max_request_line_bytes || !request.ends_with('\n') {
            return Err("invalid OAuth callback".to_string());
        }
        Ok(Some(request))
    }

    fn write_response(stream: &mut TcpStream, response: &[u8]) {
        let _ = stream.write_all(response);
    }
}

struct OauthHttpDriver;

impl OauthHttpDriver {
    fn build_client() -> Result<Client, String> {
        Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| error.to_string())
    }

    fn get_json<T: for<'de> Deserialize<'de>>(client: &Client, url: Url) -> Result<T, String> {
        Self::decode_json(client.get(url).send())
    }

    fn post_json<B: Serialize, T: for<'de> Deserialize<'de>>(
        client: &Client,
        endpoint: Url,
        body: &B,
    ) -> Result<T, String> {
        Self::decode_json(client.post(endpoint).json(body).send())
    }

    fn post_form<T: for<'de> Deserialize<'de>>(
        client: &Client,
        endpoint: Url,
        form: &[(&str, String)],
    ) -> Result<T, String> {
        Self::decode_json(client.post(endpoint).form(form).send())
    }

    fn decode_json<T: for<'de> Deserialize<'de>>(
        response: Result<Response, reqwest::Error>,
    ) -> Result<T, String> {
        let response = response.map_err(|error| error.to_string())?;
        let status = response.status();
        let body = response.text().map_err(|error| error.to_string())?;
        if !status.is_success() {
            return Err(format!("OAuth request failed ({status}): {body}"));
        }
        serde_json::from_str(&body).map_err(|error| format!("invalid OAuth response: {error}"))
    }
}

impl OauthCallback {
    const MAX_REQUEST_LINE_BYTES: u64 = 16 * 1024;
    const READ_TIMEOUT: Duration = Duration::from_secs(5);
    const WAIT_TIMEOUT: Duration = Duration::from_secs(300);

    pub(crate) fn bind() -> Result<Self, String> {
        let (listener, redirect) = OauthCallbackDriver::bind()?;
        Ok(Self { listener, redirect })
    }

    pub(crate) fn try_clone(&self) -> Result<Self, String> {
        let listener = OauthCallbackDriver::try_clone(&self.listener)?;
        Ok(Self {
            listener,
            redirect: self.redirect.clone(),
        })
    }

    pub(crate) fn receive_once(&self, expected_state: &str) -> Result<Option<String>, String> {
        let Some(mut stream) = OauthCallbackDriver::accept_once(&self.listener)? else {
            return Ok(None);
        };
        let Some(request) = OauthCallbackDriver::read_request_line(
            &mut stream,
            Self::READ_TIMEOUT,
            Self::MAX_REQUEST_LINE_BYTES,
        )?
        else {
            return Ok(None);
        };
        let target = request
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .ok_or_else(|| "invalid OAuth callback".to_string())?;
        if target.split('?').next().unwrap_or(target) != "/callback" {
            OauthCallbackDriver::write_response(
                &mut stream,
                b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n",
            );
            return Ok(None);
        }
        let result = Self::parse_code(target, expected_state);
        let response = match result {
            Ok(_) => b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nAuthenticated. You may close this tab.".as_slice(),
            Err(_) => b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\nOAuth failed.".as_slice(),
        };
        OauthCallbackDriver::write_response(&mut stream, response);
        result.map(Some)
    }

    pub(crate) fn wait(self, expected_state: &str) -> Result<String, String> {
        let deadline = Instant::now() + Self::WAIT_TIMEOUT;
        loop {
            if let Some(code) = self.receive_once(expected_state)? {
                return Ok(code);
            }
            if Instant::now() >= deadline {
                return Err("OAuth authorization timed out".to_string());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub(crate) fn parse_code(target: &str, expected_state: &str) -> Result<String, String> {
        let url = Url::parse(&format!("http://127.0.0.1{target}"))
            .map_err(|error| format!("invalid OAuth callback: {error}"))?;
        let values: BTreeMap<_, _> = url.query_pairs().collect();
        let state = values
            .get("state")
            .ok_or_else(|| "OAuth callback omitted state".to_string())?;
        if state.as_ref() != expected_state {
            return Err("OAuth callback state did not match".to_string());
        }
        if let Some(error) = values.get("error") {
            return Err(values
                .get("error_description")
                .map(|description| description.to_string())
                .unwrap_or_else(|| error.to_string()));
        }
        values
            .get("code")
            .map(|code| code.to_string())
            .ok_or_else(|| "OAuth callback omitted authorization code".to_string())
    }
}

impl OauthTransport {
    pub(crate) fn new() -> Result<Self, String> {
        let client = OauthHttpDriver::build_client()?;
        Ok(Self {
            client,
            #[cfg(test)]
            allow_loopback_http: false,
        })
    }

    pub(crate) fn authorizes(&self, credentials: &McpOauthCredentials, resource_url: &str) -> bool {
        if credentials.authorizes(resource_url) {
            return true;
        }
        #[cfg(test)]
        if self.allow_loopback_http {
            return Url::parse(&credentials.resource).ok() == Url::parse(resource_url).ok();
        }
        false
    }

    pub(crate) fn discover_protected(
        &self,
        resource_url: &str,
    ) -> Result<ProtectedResource, String> {
        self.discover_json(resource_url, "MCP resource", "oauth-protected-resource")
    }

    pub(crate) fn discover_authorization(
        &self,
        issuer: &str,
    ) -> Result<AuthorizationServer, String> {
        self.discover_json(issuer, "OAuth issuer", "oauth-authorization-server")
    }

    pub(crate) fn register(
        &self,
        authorization: &AuthorizationServer,
        redirect_uri: &str,
    ) -> Result<ClientRegistration, String> {
        let endpoint = authorization
            .registration_endpoint
            .as_ref()
            .ok_or_else(|| {
                "OAuth server does not support dynamic client registration".to_string()
            })?;
        let endpoint = self.endpoint_url(endpoint, "OAuth registration endpoint")?;
        OauthHttpDriver::post_json(
            &self.client,
            endpoint,
            &RegistrationRequest {
                client_name: "vmux",
                redirect_uris: [redirect_uri],
                grant_types: ["authorization_code", "refresh_token"],
                response_types: ["code"],
                token_endpoint_auth_method: "none",
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn authorization_url(
        &self,
        authorization: &AuthorizationServer,
        registration: &ClientRegistration,
        redirect_uri: &str,
        challenge: &str,
        state: &str,
        resource_url: &str,
        scopes: &[String],
    ) -> Result<Url, String> {
        let mut url = self.endpoint_url(
            &authorization.authorization_endpoint,
            "OAuth authorization endpoint",
        )?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &registration.client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", state)
            .append_pair("resource", resource_url);
        if !scopes.is_empty() {
            url.query_pairs_mut()
                .append_pair("scope", &scopes.join(" "));
        }
        Ok(url)
    }

    pub(crate) fn exchange(
        &self,
        endpoint: &str,
        registration: &ClientRegistration,
        code: &str,
        verifier: &str,
        redirect_uri: &str,
        resource: &str,
    ) -> Result<TokenResponse, String> {
        let mut form = vec![
            ("grant_type", "authorization_code".to_string()),
            ("code", code.to_string()),
            ("client_id", registration.client_id.clone()),
            ("redirect_uri", redirect_uri.to_string()),
            ("code_verifier", verifier.to_string()),
            ("resource", resource.to_string()),
        ];
        if let Some(secret) = &registration.client_secret {
            form.push(("client_secret", secret.clone()));
        }
        let endpoint = self.endpoint_url(endpoint, "OAuth token endpoint")?;
        OauthHttpDriver::post_form(&self.client, endpoint, &form)
    }

    pub(crate) fn refresh(&self, credentials: &mut McpOauthCredentials) -> Result<(), String> {
        let refresh_token = credentials
            .refresh_token
            .as_ref()
            .ok_or_else(|| "OAuth session expired and has no refresh token".to_string())?;
        let mut form = vec![
            ("grant_type", "refresh_token".to_string()),
            ("refresh_token", refresh_token.clone()),
            ("client_id", credentials.client_id.clone()),
        ];
        if let Some(secret) = &credentials.client_secret {
            form.push(("client_secret", secret.clone()));
        }
        if !credentials.resource.is_empty() {
            form.push(("resource", credentials.resource.clone()));
        }
        if !credentials.scope.is_empty() {
            form.push(("scope", credentials.scope.clone()));
        }
        let endpoint = self.endpoint_url(&credentials.token_endpoint, "OAuth token endpoint")?;
        let token: TokenResponse = OauthHttpDriver::post_form(&self.client, endpoint, &form)?;
        if token.access_token.is_empty() {
            return Err("OAuth refresh response returned an empty access token".to_string());
        }
        credentials.access_token = token.access_token;
        if token.refresh_token.is_some() {
            credentials.refresh_token = token.refresh_token;
        }
        credentials.expires_at = McpOauthCredentials::expires_at(token.expires_in);
        if let Some(scope) = token.scope {
            credentials.scope = scope;
        }
        Ok(())
    }

    pub(crate) fn endpoint_url(&self, value: &str, label: &str) -> Result<Url, String> {
        let url = Url::parse(value).map_err(|error| format!("invalid {label}: {error}"))?;
        if url.scheme() == "https" {
            return Ok(url);
        }
        #[cfg(test)]
        if self.allow_loopback_http
            && url.scheme() == "http"
            && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
        {
            return Ok(url);
        }
        Err(format!("{label} must use https"))
    }

    pub(crate) fn well_known_url(
        &self,
        value: &str,
        label: &str,
        metadata: &str,
        include_path: bool,
    ) -> Result<Url, String> {
        let mut url = self.endpoint_url(value, label)?;
        let suffix = if include_path {
            match url.path() {
                "/" => String::new(),
                path => path.to_string(),
            }
        } else {
            String::new()
        };
        url.set_path(&format!("/.well-known/{metadata}{suffix}"));
        url.set_query(None);
        url.set_fragment(None);
        Ok(url)
    }

    pub(crate) fn pkce_challenge(verifier: &str) -> String {
        Self::base64_url(digest(&SHA256, verifier.as_bytes()).as_ref())
    }

    pub(crate) fn base64_url(bytes: &[u8]) -> String {
        URL_SAFE_NO_PAD.encode(bytes)
    }

    fn discover_json<T: for<'de> Deserialize<'de>>(
        &self,
        value: &str,
        label: &str,
        metadata: &str,
    ) -> Result<T, String> {
        let suffixed = self.well_known_url(value, label, metadata, true)?;
        match OauthHttpDriver::get_json(&self.client, suffixed) {
            Ok(decoded) => Ok(decoded),
            Err(first_error) => {
                let root = self.well_known_url(value, label, metadata, false)?;
                OauthHttpDriver::get_json(&self.client, root).map_err(|_| first_error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_falls_back_from_path_suffixed_well_known_to_root() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let server_base = base.clone();
        let server = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..4 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(&mut stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap().to_string();
                seen.push(path.clone());
                let (status, body) = match path.as_str() {
                    "/.well-known/oauth-protected-resource" => (
                        "200 OK",
                        format!(r#"{{"authorization_servers":["{server_base}/tenant"]}}"#),
                    ),
                    "/.well-known/oauth-authorization-server" => (
                        "200 OK",
                        format!(
                            r#"{{"authorization_endpoint":"{server_base}/auth","token_endpoint":"{server_base}/token","registration_endpoint":"{server_base}/reg"}}"#
                        ),
                    ),
                    _ => ("404 Not Found", "not found".to_string()),
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).unwrap();
            }
            seen
        });

        let mut transport = OauthTransport::new().unwrap();
        transport.allow_loopback_http = true;
        let protected = transport
            .discover_protected(&format!("{base}/mcp"))
            .unwrap();
        assert_eq!(
            protected.authorization_servers,
            vec![format!("{base}/tenant")]
        );
        let auth = transport
            .discover_authorization(&protected.authorization_servers[0])
            .unwrap();
        assert_eq!(auth.authorization_endpoint, format!("{base}/auth"));
        assert_eq!(auth.token_endpoint, format!("{base}/token"));

        let seen = server.join().unwrap();
        assert_eq!(
            seen,
            vec![
                "/.well-known/oauth-protected-resource/mcp",
                "/.well-known/oauth-protected-resource",
                "/.well-known/oauth-authorization-server/tenant",
                "/.well-known/oauth-authorization-server",
            ]
        );
    }

    #[test]
    fn oauth_callback_handles_delayed_write_and_ignores_favicon() {
        let callback = OauthCallback::bind().unwrap();
        let port = callback.listener.local_addr().unwrap().port();
        let client = std::thread::spawn(move || {
            let mut probe = TcpStream::connect(("127.0.0.1", port)).unwrap();
            probe
                .write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .unwrap();
            drop(probe);

            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            std::thread::sleep(Duration::from_millis(60));
            stream
                .write_all(
                    b"GET /callback?code=auth123&state=expected HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                )
                .unwrap();
        });
        let code = callback.wait("expected").unwrap();
        client.join().unwrap();
        assert_eq!(code, "auth123");
    }

    #[test]
    fn pkce_challenge_uses_url_safe_base64_without_padding() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            OauthTransport::pkce_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
