use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use reqwest::blocking::{Client, Response};
use serde::{Deserialize, Serialize};
use url::Url;
use vmux_profile::mcp_credentials::McpOauthCredentials;

pub(crate) struct OauthTransport {
    client: Client,
    #[cfg(test)]
    pub(crate) allow_loopback_http: bool,
}

#[derive(Deserialize)]
pub(crate) struct ProtectedResource {
    pub(crate) authorization_servers: Vec<String>,
}

#[derive(Deserialize)]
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

#[derive(Deserialize)]
pub(crate) struct ClientRegistration {
    pub(crate) client_id: String,
    pub(crate) client_secret: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct TokenResponse {
    pub(crate) access_token: String,
    pub(crate) refresh_token: Option<String>,
    pub(crate) expires_in: Option<u64>,
    pub(crate) scope: Option<String>,
}

impl OauthTransport {
    pub(crate) fn new() -> Result<Self, String> {
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| error.to_string())?;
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

    pub(crate) fn bind_callback() -> Result<(TcpListener, String), String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|error| format!("failed to bind OAuth callback: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        Ok((listener, format!("http://127.0.0.1:{port}/callback")))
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
        Self::decode_json(
            self.client
                .post(endpoint)
                .json(&RegistrationRequest {
                    client_name: "vmux",
                    redirect_uris: [redirect_uri],
                    grant_types: ["authorization_code", "refresh_token"],
                    response_types: ["code"],
                    token_endpoint_auth_method: "none",
                })
                .send(),
        )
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
        Self::decode_json(self.client.post(endpoint).form(&form).send())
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
        let token: TokenResponse =
            Self::decode_json(self.client.post(endpoint).form(&form).send())?;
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

    fn discover_json<T: for<'de> Deserialize<'de>>(
        &self,
        value: &str,
        label: &str,
        metadata: &str,
    ) -> Result<T, String> {
        let suffixed = self.well_known_url(value, label, metadata, true)?;
        match self.get_json(suffixed) {
            Ok(decoded) => Ok(decoded),
            Err(first_error) => {
                let root = self.well_known_url(value, label, metadata, false)?;
                self.get_json(root).map_err(|_| first_error)
            }
        }
    }

    fn get_json<T: for<'de> Deserialize<'de>>(&self, url: Url) -> Result<T, String> {
        Self::decode_json(self.client.get(url).send())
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

    fn well_known_url(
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

    pub(crate) fn wait_for_callback(
        listener: TcpListener,
        expected_state: &str,
    ) -> Result<String, String> {
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            match listener.accept() {
                Ok((mut stream, _)) => return Self::read_callback(&mut stream, expected_state),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err("OAuth authorization timed out".to_string());
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(error) => return Err(format!("OAuth callback failed: {error}")),
            }
        }
    }

    fn read_callback(stream: &mut TcpStream, expected_state: &str) -> Result<String, String> {
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|error| error.to_string())?;
        let max_bytes: u64 = 16 * 1024;
        let mut request = String::new();
        let mut reader = BufReader::new(&mut *stream).take(max_bytes + 1);
        let length = reader
            .read_line(&mut request)
            .map_err(|error| format!("failed to read OAuth callback: {error}"))?;
        if length == 0 || length as u64 > max_bytes || !request.ends_with('\n') {
            return Err("invalid OAuth callback".to_string());
        }
        let target = request
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .ok_or_else(|| "invalid OAuth callback".to_string())?;
        let result = Self::parse_callback_code(target, expected_state);
        let response = match result {
            Ok(_) => b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nAuthenticated. You may close this tab.".as_slice(),
            Err(_) => b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\nOAuth failed.".as_slice(),
        };
        let _ = stream.write_all(response);
        result
    }

    fn parse_callback_code(target: &str, expected_state: &str) -> Result<String, String> {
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

    pub(crate) fn base64_url(bytes: &[u8]) -> String {
        let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let first = chunk[0];
            let second = chunk.get(1).copied().unwrap_or_default();
            let third = chunk.get(2).copied().unwrap_or_default();
            encoded.push(table[(first >> 2) as usize] as char);
            encoded.push(table[(((first & 0b11) << 4) | (second >> 4)) as usize] as char);
            if chunk.len() > 1 {
                encoded.push(table[(((second & 0b1111) << 2) | (third >> 6)) as usize] as char);
            }
            if chunk.len() > 2 {
                encoded.push(table[(third & 0b111111) as usize] as char);
            }
        }
        encoded
    }
}
