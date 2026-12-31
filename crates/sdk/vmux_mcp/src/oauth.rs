#[cfg(test)]
use std::io::{BufRead, BufReader, Write};
#[cfg(test)]
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bevy_ecs::prelude::Component;
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;
use vmux_http::client::{
    BoundedResponse, Client, ClientConfig, ClientRequest, ClientResponse as Response,
    RedirectPolicy,
};
use vmux_http::{HeaderName, HeaderValue, Method};
use vmux_profile::mcp_credentials::{McpOauthCredentials, McpResourceAuthorized, McpTokenExpiry};

#[cfg(test)]
pub(crate) use super::oauth_callback::OauthCallbackTarget;
pub(crate) use super::oauth_callback::{
    CancelledWait, CancelledWaitDone, OauthCallback, OauthCallbackCode, OauthCallbackPoll,
    OauthCallbackPoller,
};

const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

#[derive(Component, Clone)]
pub(crate) struct OauthTransport(pub(crate) OauthClient);

#[derive(Component, Clone, Deserialize)]
pub(crate) struct ProtectedResource {
    pub(crate) authorization_servers: Vec<String>,
}

#[derive(Component, Clone, Default, Deserialize)]
pub(crate) struct AuthorizationServer {
    #[serde(default)]
    pub(crate) device_authorization_endpoint: Option<String>,
    pub(crate) authorization_endpoint: String,
    pub(crate) token_endpoint: String,
    pub(crate) registration_endpoint: Option<String>,
}

#[derive(Component, Clone, Deserialize)]
pub(crate) struct DeviceAuthorization {
    pub(crate) device_code: String,
    pub(crate) user_code: String,
    pub(crate) verification_uri: String,
    pub(crate) expires_in: u64,
    pub(crate) interval: Option<u64>,
}

#[derive(Component, Clone, Deserialize)]
pub(crate) struct DeviceToken {
    pub(crate) access_token: Option<String>,
    pub(crate) refresh_token: Option<String>,
    pub(crate) expires_in: Option<u64>,
    pub(crate) scope: Option<String>,
    pub(crate) error: Option<String>,
}

pub(crate) struct DevicePollOutcomeStep {
    pub(crate) token: Option<TokenResponse>,
    pub(crate) next_interval: u64,
}

impl TryFrom<(DeviceToken, u64)> for DevicePollOutcomeStep {
    type Error = String;

    fn try_from((token, interval): (DeviceToken, u64)) -> Result<Self, Self::Error> {
        if let Some(access_token) = token.access_token {
            if access_token.is_empty() {
                return Err("Authentication returned an empty token".to_string());
            }
            return Ok(Self {
                token: Some(TokenResponse {
                    access_token,
                    refresh_token: token.refresh_token,
                    expires_in: token.expires_in,
                    scope: token.scope,
                }),
                next_interval: interval,
            });
        }
        match token.error.as_deref() {
            Some("authorization_pending") => Ok(Self {
                token: None,
                next_interval: interval,
            }),
            Some("slow_down") => Ok(Self {
                token: None,
                next_interval: interval.saturating_add(5).min(900),
            }),
            Some("access_denied") => Err("Authentication was denied".to_string()),
            Some("expired_token") => Err("Authentication timed out".to_string()),
            _ => Err("Authentication failed".to_string()),
        }
    }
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

#[derive(Clone)]
pub(crate) struct OauthClient {
    client: Client,
    #[cfg(test)]
    pub(crate) allow_loopback_http: bool,
}

impl TryFrom<()> for OauthClient {
    type Error = String;

    fn try_from((): ()) -> Result<Self, Self::Error> {
        let client = Client::try_from(ClientConfig {
            timeout: Duration::from_secs(30),
            user_agent: Some("Vmux".into()),
            redirect: RedirectPolicy::None,
            ..Default::default()
        })
        .map_err(|error| error.to_string())?;
        Ok(Self {
            client,
            #[cfg(test)]
            allow_loopback_http: false,
        })
    }
}

pub(crate) struct OauthResourceAuthorized(pub(crate) bool);

impl From<(&OauthClient, &McpOauthCredentials, &str)> for OauthResourceAuthorized {
    fn from(
        (client, credentials, resource_url): (&OauthClient, &McpOauthCredentials, &str),
    ) -> Self {
        if McpResourceAuthorized::from((credentials, resource_url)).0 {
            return Self(true);
        }
        #[cfg(test)]
        if client.allow_loopback_http {
            return Self(Url::parse(&credentials.resource).ok() == Url::parse(resource_url).ok());
        }
        #[cfg(not(test))]
        let _ = client;
        Self(false)
    }
}

pub(crate) struct OauthEndpointUrl(pub(crate) Url);

impl TryFrom<(&OauthClient, &str, &str)> for OauthEndpointUrl {
    type Error = String;

    fn try_from((client, value, label): (&OauthClient, &str, &str)) -> Result<Self, Self::Error> {
        let url = Url::parse(value).map_err(|error| format!("invalid {label}: {error}"))?;
        if url.scheme() == "https" {
            return Ok(Self(url));
        }
        #[cfg(test)]
        if client.allow_loopback_http
            && url.scheme() == "http"
            && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
        {
            return Ok(Self(url));
        }
        #[cfg(not(test))]
        let _ = client;
        Err(format!("{label} must use https"))
    }
}

pub(crate) struct OauthWellKnownUrl(pub(crate) Url);

impl TryFrom<(&OauthClient, &str, &str, &str, bool)> for OauthWellKnownUrl {
    type Error = String;

    fn try_from(
        (client, value, label, metadata, include_path): (&OauthClient, &str, &str, &str, bool),
    ) -> Result<Self, Self::Error> {
        let mut url = OauthEndpointUrl::try_from((client, value, label))?.0;
        let suffix = if include_path && url.path() != "/" {
            url.path().to_string()
        } else {
            String::new()
        };
        url.set_path(&format!("/.well-known/{metadata}{suffix}"));
        url.set_query(None);
        url.set_fragment(None);
        Ok(Self(url))
    }
}

struct OauthResponseBody(String);

impl TryFrom<Response> for OauthResponseBody {
    type Error = String;

    fn try_from(response: Response) -> Result<Self, Self::Error> {
        let bytes = Vec::<u8>::try_from(BoundedResponse(
            response,
            MAX_RESPONSE_BYTES,
            "OAuth response",
        ))
        .map_err(|error| error.to_string())?;
        String::from_utf8(bytes)
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

struct OauthJsonResponse<T>(T);

impl<T: for<'de> Deserialize<'de>> TryFrom<(&OauthClient, ClientRequest)> for OauthJsonResponse<T> {
    type Error = String;

    fn try_from((client, request): (&OauthClient, ClientRequest)) -> Result<Self, Self::Error> {
        let response =
            Response::try_from((&client.client, request)).map_err(|error| error.to_string())?;
        let status = response.status;
        let body = OauthResponseBody::try_from(response)?.0;
        if !status.is_success() {
            return Err(format!("OAuth request failed ({status}): {body}"));
        }
        serde_json::from_str(&body)
            .map(Self)
            .map_err(|error| format!("invalid OAuth response: {error}"))
    }
}

struct OauthMetadataResponse<T>(T);

impl<T: for<'de> Deserialize<'de>> TryFrom<(&OauthClient, &str, &str, &str)>
    for OauthMetadataResponse<T>
{
    type Error = String;

    fn try_from(
        (client, value, label, metadata): (&OauthClient, &str, &str, &str),
    ) -> Result<Self, Self::Error> {
        let suffixed = OauthWellKnownUrl::try_from((client, value, label, metadata, true))?.0;
        match OauthJsonResponse::<T>::try_from((client, ClientRequest::from(suffixed))) {
            Ok(parsed) => Ok(Self(parsed.0)),
            Err(first_error) => {
                let root = OauthWellKnownUrl::try_from((client, value, label, metadata, false))?.0;
                OauthJsonResponse::<T>::try_from((client, ClientRequest::from(root)))
                    .map(|parsed| Self(parsed.0))
                    .map_err(|_| first_error)
            }
        }
    }
}

impl TryFrom<(&OauthClient, &str)> for ProtectedResource {
    type Error = String;

    fn try_from((client, resource_url): (&OauthClient, &str)) -> Result<Self, Self::Error> {
        Ok(OauthMetadataResponse::try_from((
            client,
            resource_url,
            "MCP resource",
            "oauth-protected-resource",
        ))?
        .0)
    }
}

impl TryFrom<(&OauthClient, &str)> for AuthorizationServer {
    type Error = String;

    fn try_from((client, issuer): (&OauthClient, &str)) -> Result<Self, Self::Error> {
        Ok(OauthMetadataResponse::try_from((
            client,
            issuer,
            "OAuth issuer",
            "oauth-authorization-server",
        ))?
        .0)
    }
}

impl TryFrom<(&OauthClient, &AuthorizationServer, &str)> for ClientRegistration {
    type Error = String;

    fn try_from(
        (client, authorization, redirect_uri): (&OauthClient, &AuthorizationServer, &str),
    ) -> Result<Self, Self::Error> {
        let endpoint = authorization
            .registration_endpoint
            .as_ref()
            .ok_or_else(|| {
                "OAuth server does not support dynamic client registration".to_string()
            })?;
        let endpoint =
            OauthEndpointUrl::try_from((client, endpoint.as_str(), "OAuth registration endpoint"))?
                .0;
        let body = serde_json::to_vec(&RegistrationRequest {
            client_name: "vmux",
            redirect_uris: [redirect_uri],
            grant_types: ["authorization_code", "refresh_token"],
            response_types: ["code"],
            token_endpoint_auth_method: "none",
        })
        .map_err(|error| error.to_string())?;
        let req = ClientRequest::from((
            ClientRequest::from((Method::POST, endpoint)),
            HeaderName::from_static("content-type"),
            HeaderValue::from_static("application/json"),
        ));
        let req = ClientRequest::from((req, body));
        Ok(OauthJsonResponse::try_from((client, req))?.0)
    }
}

pub(crate) struct OauthAuthorizationRequest<'a> {
    pub(crate) client: &'a OauthClient,
    pub(crate) authorization: &'a AuthorizationServer,
    pub(crate) registration: &'a ClientRegistration,
    pub(crate) redirect_uri: &'a str,
    pub(crate) challenge: &'a str,
    pub(crate) state: &'a str,
    pub(crate) resource_url: &'a str,
    pub(crate) scopes: &'a [String],
}

pub(crate) struct OauthAuthorizationUrl(pub(crate) Url);

impl TryFrom<OauthAuthorizationRequest<'_>> for OauthAuthorizationUrl {
    type Error = String;

    fn try_from(req: OauthAuthorizationRequest<'_>) -> Result<Self, Self::Error> {
        let mut url = OauthEndpointUrl::try_from((
            req.client,
            req.authorization.authorization_endpoint.as_str(),
            "OAuth authorization endpoint",
        ))?
        .0;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &req.registration.client_id)
            .append_pair("redirect_uri", req.redirect_uri)
            .append_pair("code_challenge", req.challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", req.state)
            .append_pair("resource", req.resource_url);
        if !req.scopes.is_empty() {
            url.query_pairs_mut()
                .append_pair("scope", &req.scopes.join(" "));
        }
        Ok(Self(url))
    }
}

pub(crate) struct TokenExchangeRequest<'a> {
    pub(crate) client: &'a OauthClient,
    pub(crate) endpoint: &'a str,
    pub(crate) registration: &'a ClientRegistration,
    pub(crate) code: &'a str,
    pub(crate) verifier: &'a str,
    pub(crate) redirect_uri: &'a str,
    pub(crate) resource: &'a str,
}

impl TryFrom<TokenExchangeRequest<'_>> for TokenResponse {
    type Error = String;

    fn try_from(req: TokenExchangeRequest<'_>) -> Result<Self, Self::Error> {
        let mut form = vec![
            ("grant_type", "authorization_code".to_string()),
            ("code", req.code.to_string()),
            ("client_id", req.registration.client_id.clone()),
            ("redirect_uri", req.redirect_uri.to_string()),
            ("code_verifier", req.verifier.to_string()),
            ("resource", req.resource.to_string()),
        ];
        if let Some(secret) = &req.registration.client_secret {
            form.push(("client_secret", secret.clone()));
        }
        let endpoint =
            OauthEndpointUrl::try_from((req.client, req.endpoint, "OAuth token endpoint"))?.0;
        let request = ClientRequest::from((
            ClientRequest::from((Method::POST, endpoint)),
            form.as_slice(),
        ));
        Ok(OauthJsonResponse::try_from((req.client, request))?.0)
    }
}

pub(crate) struct RefreshedOauthCredentials(pub(crate) McpOauthCredentials);

impl TryFrom<(&OauthClient, McpOauthCredentials)> for RefreshedOauthCredentials {
    type Error = String;

    fn try_from(
        (client, mut credentials): (&OauthClient, McpOauthCredentials),
    ) -> Result<Self, Self::Error> {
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
        let endpoint = OauthEndpointUrl::try_from((
            client,
            credentials.token_endpoint.as_str(),
            "OAuth token endpoint",
        ))?
        .0;
        let request = ClientRequest::from((
            ClientRequest::from((Method::POST, endpoint)),
            form.as_slice(),
        ));
        let token: TokenResponse = OauthJsonResponse::try_from((client, request))?.0;
        if token.access_token.is_empty() {
            return Err("OAuth refresh response returned an empty access token".to_string());
        }
        credentials.access_token = token.access_token;
        if token.refresh_token.is_some() {
            credentials.refresh_token = token.refresh_token;
        }
        credentials.expires_at = McpTokenExpiry::from(token.expires_in).0;
        if let Some(scope) = token.scope {
            credentials.scope = scope;
        }
        Ok(Self(credentials))
    }
}

impl TryFrom<(&OauthClient, &str, &str, &[String])> for DeviceAuthorization {
    type Error = String;

    fn try_from(
        (client, endpoint, client_id, scopes): (&OauthClient, &str, &str, &[String]),
    ) -> Result<Self, Self::Error> {
        let endpoint =
            OauthEndpointUrl::try_from((client, endpoint, "device authorization endpoint"))?.0;
        let scope = scopes.join(" ");
        let req = ClientRequest::try_from((
            ClientRequest::from((Method::POST, endpoint)),
            "Accept",
            "application/json",
        ))
        .map_err(|error| error.to_string())?;
        let req = ClientRequest::from((
            req,
            [("client_id", client_id), ("scope", scope.as_str())].as_slice(),
        ));
        Ok(OauthJsonResponse::try_from((client, req))?.0)
    }
}

impl TryFrom<(&OauthClient, &str, &str, &str)> for DeviceToken {
    type Error = String;

    fn try_from(
        (client, endpoint, client_id, device_code): (&OauthClient, &str, &str, &str),
    ) -> Result<Self, Self::Error> {
        let endpoint = OauthEndpointUrl::try_from((client, endpoint, "token endpoint"))?.0;
        let req = ClientRequest::try_from((
            ClientRequest::from((Method::POST, endpoint)),
            "Accept",
            "application/json",
        ))
        .map_err(|error| error.to_string())?;
        let req = ClientRequest::from((
            req,
            [
                ("client_id", client_id),
                ("device_code", device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ]
            .as_slice(),
        ));
        let response =
            Response::try_from((&client.client, req)).map_err(|error| error.to_string())?;
        let body = OauthResponseBody::try_from(response)?.0;
        serde_json::from_str(&body).map_err(|error| error.to_string())
    }
}

pub(crate) struct OauthAccount(pub(crate) Option<String>);

impl TryFrom<(&OauthClient, &str, &str)> for OauthAccount {
    type Error = String;

    fn try_from(
        (client, endpoint, access_token): (&OauthClient, &str, &str),
    ) -> Result<Self, Self::Error> {
        let endpoint = OauthEndpointUrl::try_from((client, endpoint, "account endpoint"))?.0;
        let req = ClientRequest::try_from((ClientRequest::from(endpoint), access_token))
            .map_err(|error| error.to_string())?;
        let value: Value = OauthJsonResponse::try_from((client, req))?.0;
        Ok(Self(
            value
                .get("preferred_username")
                .or_else(|| value.get("login"))
                .or_else(|| value.get("name"))
                .and_then(Value::as_str)
                .map(str::to_string),
        ))
    }
}

pub(crate) struct PkceVerifier(pub(crate) String);

pub(crate) struct PkceChallenge(pub(crate) String);

impl From<&PkceVerifier> for PkceChallenge {
    fn from(verifier: &PkceVerifier) -> Self {
        Self(URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.0.as_bytes()).as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    #[test]
    fn discover_falls_back_from_path_suffixed_well_known_to_root() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let server_base = base.clone();
        let server = thread::spawn(move || {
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

        let mut client = OauthClient::try_from(()).unwrap();
        client.allow_loopback_http = true;
        let protected =
            ProtectedResource::try_from((&client, format!("{base}/mcp").as_str())).unwrap();
        assert_eq!(
            protected.authorization_servers,
            vec![format!("{base}/tenant")]
        );
        let auth =
            AuthorizationServer::try_from((&client, protected.authorization_servers[0].as_str()))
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
        let callback = OauthCallback::try_from(()).unwrap();
        let port = callback.listener.local_addr().unwrap().port();
        let client = thread::spawn(move || {
            let mut probe = TcpStream::connect(("127.0.0.1", port)).unwrap();
            probe
                .write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .unwrap();
            drop(probe);

            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            thread::sleep(Duration::from_millis(60));
            stream
                .write_all(
                    b"GET /callback?code=auth123&state=expected HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                )
                .unwrap();
        });
        let code = OauthCallbackCode::try_from((OauthCallbackPoller::from(callback), "expected"))
            .unwrap()
            .0;
        client.join().unwrap();
        assert_eq!(code, "auth123");
    }

    #[test]
    fn pkce_challenge_uses_url_safe_base64_without_padding() {
        let verifier = PkceVerifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into());
        assert_eq!(
            PkceChallenge::from(&verifier).0,
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
