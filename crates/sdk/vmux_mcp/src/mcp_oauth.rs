use std::error::Error;
use std::fmt;
#[cfg(test)]
use std::path::PathBuf;

use vmux_profile::mcp_credentials::{
    McpCredentialAccess, McpCredentialAccessError, McpCredentialRead, McpCredentialRefresh,
    McpCredentialWrite, McpOauthCredentials, McpTokenExpiringSoon, McpTokenExpiry,
};
use vmux_profile::{Paths, Profile};
use zeroize::Zeroize;

use crate::mcp_config::{ResolvedServer, ServerOauthConfig};
use crate::mcp_oauth_storage::{LoadedOauthCredentials, McpOauthStorage, OauthStorageOutcome};
use crate::oauth::{
    AuthorizationServer, ClientRegistration, OauthAuthorizationRequest, OauthAuthorizationUrl,
    OauthCallback, OauthCallbackCode, OauthCallbackPoller, OauthClient, OauthResourceAuthorized,
    PkceChallenge, PkceVerifier, ProtectedResource, RefreshedOauthCredentials,
    TokenExchangeRequest, TokenResponse,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpOauthError {
    ClientInit(String),
    ServerNotFound(String),
    ServerUntrusted(String),
    NotConfiguredForOauth(String),
    MissingAuthorizationServer,
    NotAuthenticated(String),
    CredentialsRemoved(String),
    ResourceMismatch {
        server_id: String,
        resource_url: String,
    },
    Storage(String),
    Authorization(String),
}

impl fmt::Display for McpOauthError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClientInit(detail) | Self::Storage(detail) | Self::Authorization(detail) => {
                formatter.write_str(detail)
            }
            Self::ServerNotFound(server_id) => {
                write!(formatter, "MCP server not found: {server_id}")
            }
            Self::ServerUntrusted(server_id) => write!(
                formatter,
                "MCP server \"{server_id}\" is untrusted; trust it before authenticating"
            ),
            Self::NotConfiguredForOauth(server_id) => {
                write!(
                    formatter,
                    "MCP server \"{server_id}\" is not configured for OAuth"
                )
            }
            Self::MissingAuthorizationServer => {
                formatter.write_str("MCP server did not advertise an authorization server")
            }
            Self::NotAuthenticated(server_id) => write!(
                formatter,
                "MCP server \"{server_id}\" is not authenticated; run `vmux tools mcp auth {server_id}`"
            ),
            Self::CredentialsRemoved(server_id) => {
                write!(formatter, "MCP server \"{server_id}\" credentials removed")
            }
            Self::ResourceMismatch {
                server_id,
                resource_url,
            } => write!(
                formatter,
                "stored OAuth credentials for \"{server_id}\" do not match {resource_url}"
            ),
        }
    }
}

impl Error for McpOauthError {}

impl From<McpCredentialAccessError<McpOauthError>> for McpOauthError {
    fn from(error: McpCredentialAccessError<McpOauthError>) -> Self {
        match error {
            McpCredentialAccessError::LockPoisoned(detail) => Self::Storage(detail),
            McpCredentialAccessError::Operation(inner) => inner,
        }
    }
}

pub struct OauthFlow {
    storage: McpOauthStorage,
    access: McpCredentialAccess,
    client: OauthClient,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OauthStatus {
    Connected,
    Expired,
    Missing,
    ResourceMismatch,
    Unreadable,
}

impl From<OauthStatus> for &'static str {
    fn from(status: OauthStatus) -> Self {
        match status {
            OauthStatus::Connected => "oauth: connected",
            OauthStatus::Expired => "oauth: expired (refreshable)",
            OauthStatus::Missing => "oauth: not authenticated",
            OauthStatus::ResourceMismatch => "oauth: URL mismatch (re-auth required)",
            OauthStatus::Unreadable => "oauth: credential unreadable",
        }
    }
}

struct ZeroizedCredentials(McpOauthCredentials);

impl Drop for ZeroizedCredentials {
    fn drop(&mut self) {
        self.0.token_endpoint.zeroize();
        self.0.client_id.zeroize();
        self.0.client_secret.zeroize();
        self.0.access_token.zeroize();
        self.0.refresh_token.zeroize();
        self.0.scope.zeroize();
        self.0.resource.zeroize();
    }
}

impl From<(&OauthFlow, &str, &str)> for OauthStatus {
    fn from((flow, server_id, resource_url): (&OauthFlow, &str, &str)) -> Self {
        let credentials = match LoadedOauthCredentials::try_from((&flow.storage, server_id)) {
            Ok(LoadedOauthCredentials(Some(raw))) => ZeroizedCredentials(raw),
            Ok(LoadedOauthCredentials(None)) => return Self::Missing,
            Err(_) => return Self::Unreadable,
        };
        if !OauthResourceAuthorized::from((&flow.client, &credentials.0, resource_url)).0 {
            Self::ResourceMismatch
        } else if McpTokenExpiringSoon::from(&credentials.0).0 {
            Self::Expired
        } else {
            Self::Connected
        }
    }
}

pub(crate) struct OauthLoggedOut;

impl TryFrom<(&OauthFlow, &str)> for OauthLoggedOut {
    type Error = McpOauthError;

    fn try_from((flow, server_id): (&OauthFlow, &str)) -> Result<Self, Self::Error> {
        McpCredentialWrite::try_from((&flow.access, || {
            OauthStorageOutcome::try_from((&flow.storage, server_id))
        }))
        .map(|_| Self)
        .map_err(|error| McpOauthError::Storage(error.to_string()))
    }
}

impl<F: FnOnce(&str) -> Result<(), String>> TryFrom<(&OauthFlow, &[ResolvedServer], &str, F)>
    for ZeroizedCredentials
{
    type Error = McpOauthError;

    fn try_from(
        (flow, servers, server_id, open_url): (&OauthFlow, &[ResolvedServer], &str, F),
    ) -> Result<Self, Self::Error> {
        let Some(server) = servers.iter().find(|server| server.id == server_id) else {
            return Err(McpOauthError::ServerNotFound(server_id.to_string()));
        };
        if !server.trusted {
            return Err(McpOauthError::ServerUntrusted(server_id.to_string()));
        }
        let ServerOauthConfig {
            url: resource_url,
            scopes,
        } = ServerOauthConfig::try_from(&server.spec)
            .map_err(|()| McpOauthError::NotConfiguredForOauth(server_id.to_string()))?;
        let err = McpOauthError::Authorization;
        let callback = OauthCallback::try_from(()).map_err(err)?;
        let protected = ProtectedResource::try_from((&flow.client, resource_url)).map_err(err)?;
        let issuer = protected
            .authorization_servers
            .first()
            .ok_or(McpOauthError::MissingAuthorizationServer)?;
        let authorization =
            AuthorizationServer::try_from((&flow.client, issuer.as_str())).map_err(err)?;
        let redirect = &callback.redirect;
        let registration =
            ClientRegistration::try_from((&flow.client, &authorization, redirect.as_str()))
                .map_err(err)?;
        let verifier = PkceVerifier(format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        ));
        let challenge = PkceChallenge::from(&verifier).0;
        let state = uuid::Uuid::new_v4().simple().to_string();
        let auth_url = OauthAuthorizationUrl::try_from(OauthAuthorizationRequest {
            client: &flow.client,
            authorization: &authorization,
            registration: &registration,
            redirect_uri: redirect,
            challenge: &challenge,
            state: &state,
            resource_url,
            scopes,
        })
        .map_err(err)?
        .0;
        open_url(auth_url.as_str()).map_err(err)?;
        let redirect_uri = callback.redirect.clone();
        let code =
            OauthCallbackCode::try_from((OauthCallbackPoller::from(callback), state.as_str()))
                .map_err(err)?
                .0;
        let token = TokenResponse::try_from(TokenExchangeRequest {
            client: &flow.client,
            endpoint: &authorization.token_endpoint,
            registration: &registration,
            code: &code,
            verifier: &verifier.0,
            redirect_uri: &redirect_uri,
            resource: resource_url,
        })
        .map_err(err)?;
        Ok(Self(McpOauthCredentials {
            account: None,
            token_endpoint: authorization.token_endpoint,
            client_id: registration.client_id,
            client_secret: registration.client_secret,
            access_token: token.access_token,
            refresh_token: token.refresh_token,
            expires_at: McpTokenExpiry::from(token.expires_in).0,
            scope: token.scope.unwrap_or_else(|| scopes.join(" ")),
            resource: resource_url.to_string(),
        }))
    }
}

pub struct OauthAccessToken(pub String);

impl TryFrom<(&OauthFlow, &str, &str, bool)> for OauthAccessToken {
    type Error = McpOauthError;

    fn try_from(
        (flow, server_id, resource_url, force_refresh): (&OauthFlow, &str, &str, bool),
    ) -> Result<Self, Self::Error> {
        let load_for = || -> Result<Option<ZeroizedCredentials>, McpOauthError> {
            let Some(raw) = LoadedOauthCredentials::try_from((&flow.storage, server_id))
                .map_err(McpOauthError::Storage)?
                .0
            else {
                return Ok(None);
            };
            if !OauthResourceAuthorized::from((&flow.client, &raw, resource_url)).0 {
                return Err(McpOauthError::ResourceMismatch {
                    server_id: server_id.into(),
                    resource_url: resource_url.into(),
                });
            }
            Ok(Some(ZeroizedCredentials(raw)))
        };
        let read = || {
            McpCredentialRead::try_from((&flow.access, load_for))
                .map(|read| read.0)
                .map_err(McpOauthError::from)
        };
        let current = read()?.ok_or_else(|| McpOauthError::NotAuthenticated(server_id.into()))?;
        let usable = |c: &ZeroizedCredentials| {
            (!force_refresh && !McpTokenExpiringSoon::from(&c.0).0 && !c.0.access_token.is_empty())
                .then(|| c.0.access_token.clone())
        };
        if let Some(token) = usable(&current) {
            return Ok(Self(token));
        }
        let removed = || McpOauthError::CredentialsRemoved(server_id.to_string());
        let refresh = || {
            let latest = read()?.ok_or_else(removed)?;
            if let Some(token) = usable(&latest) {
                return Ok(token);
            }
            let refreshed = ZeroizedCredentials(
                RefreshedOauthCredentials::try_from((&flow.client, latest.0.clone()))
                    .map_err(McpOauthError::Authorization)?
                    .0,
            );
            let commit = || -> Result<String, McpOauthError> {
                let stored = load_for()?.ok_or_else(removed)?;
                if stored.0 != latest.0 && !stored.0.access_token.is_empty() {
                    return Ok(stored.0.access_token.clone());
                }
                OauthStorageOutcome::try_from((&flow.storage, server_id, &refreshed.0))
                    .map_err(McpOauthError::Storage)?;
                Ok(refreshed.0.access_token.clone())
            };
            McpCredentialWrite::try_from((&flow.access, commit))
                .map(|written| written.0)
                .map_err(McpOauthError::from)
        };
        McpCredentialRefresh::try_from((&flow.access, refresh))
            .map(|refreshed| Self(refreshed.0))
            .map_err(McpOauthError::from)
    }
}

impl TryFrom<(Profile, Paths)> for OauthFlow {
    type Error = McpOauthError;

    fn try_from((profile, paths): (Profile, Paths)) -> Result<Self, Self::Error> {
        Ok(Self {
            storage: McpOauthStorage::from((profile, paths)),
            access: McpCredentialAccess::default(),
            client: OauthClient::try_from(()).map_err(McpOauthError::ClientInit)?,
        })
    }
}

pub struct OauthAuthorized;

impl<F: FnOnce(&str) -> Result<(), String>> TryFrom<(&OauthFlow, &[ResolvedServer], &str, F)>
    for OauthAuthorized
{
    type Error = McpOauthError;

    fn try_from(
        (flow, servers, server_id, open_url): (&OauthFlow, &[ResolvedServer], &str, F),
    ) -> Result<Self, Self::Error> {
        let credentials = ZeroizedCredentials::try_from((flow, servers, server_id, open_url))?;
        McpCredentialWrite::try_from((&flow.access, || {
            OauthStorageOutcome::try_from((&flow.storage, server_id, &credentials.0))
        }))
        .map(|_| Self)
        .map_err(|error| McpOauthError::Storage(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    impl OauthFlow {
        pub(crate) fn for_loopback_test(profile_dir: PathBuf, profile_name: String) -> Self {
            let profile = Profile::from(&profile_name);
            let paths = Paths::from((profile.clone(), profile_dir));
            let mut flow = Self::try_from((profile, paths)).unwrap();
            flow.client.allow_loopback_http = true;
            flow
        }

        pub(crate) fn store_credentials(
            &self,
            server_id: &str,
            credentials: &McpOauthCredentials,
        ) -> Result<(), String> {
            OauthStorageOutcome::try_from((&self.storage, server_id, credentials)).map(|_| ())
        }

        pub(crate) fn load_credentials(
            &self,
            server_id: &str,
        ) -> Result<Option<McpOauthCredentials>, String> {
            LoadedOauthCredentials::try_from((&self.storage, server_id)).map(|loaded| loaded.0)
        }
    }

    #[test]
    fn two_servers_sharing_one_remote_url_maintain_isolated_tokens_and_refresh() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let server_thread = thread::spawn(move || {
            for expected_refresh in ["refresh-vmx", "refresh-mistral"] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let count = stream.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..count]);
                assert!(req.contains(expected_refresh));
                let next = if expected_refresh == "refresh-vmx" {
                    r#"{"access_token":"tok-vmx-2","refresh_token":"refresh-vmx-2","expires_in":3600}"#
                } else {
                    r#"{"access_token":"tok-mistral-2","refresh_token":"refresh-mistral-2","expires_in":3600}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{next}",
                    next.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let resource = format!("{base}/mcp");
        let flow = OauthFlow::for_loopback_test(dir.path().to_path_buf(), "test".into());
        for (id, token, refresh) in [
            ("linear-vmx", "tok-vmx-1", "refresh-vmx"),
            ("linear-mistral", "tok-mistral-1", "refresh-mistral"),
        ] {
            OauthStorageOutcome::try_from((
                &flow.storage,
                id,
                &McpOauthCredentials {
                    account: None,
                    token_endpoint: format!("{base}/token"),
                    client_id: format!("cid-{id}"),
                    client_secret: None,
                    access_token: token.into(),
                    refresh_token: Some(refresh.into()),
                    expires_at: 1,
                    scope: "read write".into(),
                    resource: resource.clone(),
                },
            ))
            .unwrap();
        }

        assert_eq!(
            OauthStatus::from((&flow, "linear-vmx", resource.as_str())),
            OauthStatus::Expired
        );
        let tok_vmx = OauthAccessToken::try_from((&flow, "linear-vmx", resource.as_str(), false))
            .unwrap()
            .0;
        let tok_mistral =
            OauthAccessToken::try_from((&flow, "linear-mistral", resource.as_str(), false))
                .unwrap()
                .0;
        assert_eq!(tok_vmx, "tok-vmx-2");
        assert_eq!(tok_mistral, "tok-mistral-2");
        assert_eq!(
            OauthStatus::from((&flow, "linear-vmx", resource.as_str())),
            OauthStatus::Connected
        );

        OauthLoggedOut::try_from((&flow, "linear-mistral")).unwrap();
        assert_eq!(
            OauthStatus::from((&flow, "linear-mistral", resource.as_str())),
            OauthStatus::Missing
        );
        assert_eq!(
            OauthAccessToken::try_from((&flow, "linear-vmx", resource.as_str(), false))
                .unwrap()
                .0,
            "tok-vmx-2"
        );
        server_thread.join().unwrap();
    }
}
