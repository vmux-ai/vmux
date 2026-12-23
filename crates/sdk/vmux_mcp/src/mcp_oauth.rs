use std::fmt;
#[cfg(test)]
use std::path::PathBuf;

use vmux_profile::mcp_credentials::{
    McpCredentialAccess, McpCredentialAccessError, McpOauthCredentials,
};
use vmux_profile::{Profile, ProfilePaths};
use zeroize::Zeroize;

use crate::mcp_config::McpResolvedServer;
use crate::mcp_oauth_storage::McpOauthStorage;
use crate::oauth::{
    OauthCallbackPoller, OauthClient, OauthDiscovery, OauthTokenClient, PkceVerifier,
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

impl std::error::Error for McpOauthError {}

impl From<McpCredentialAccessError<McpOauthError>> for McpOauthError {
    fn from(error: McpCredentialAccessError<McpOauthError>) -> Self {
        match error {
            McpCredentialAccessError::LockPoisoned(detail) => Self::Storage(detail),
            McpCredentialAccessError::Operation(inner) => inner,
        }
    }
}

pub struct McpOauthFlow {
    storage: McpOauthStorage,
    access: McpCredentialAccess,
    client: OauthClient,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpOauthStatus {
    Connected,
    Expired,
    Missing,
    ResourceMismatch,
    Unreadable,
}

impl McpOauthStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Connected => "oauth: connected",
            Self::Expired => "oauth: expired (refreshable)",
            Self::Missing => "oauth: not authenticated",
            Self::ResourceMismatch => "oauth: URL mismatch (re-auth required)",
            Self::Unreadable => "oauth: credential unreadable",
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

struct McpOauthAuthorizer {
    client: OauthClient,
}

impl McpOauthAuthorizer {
    fn authorize(
        &self,
        resource_url: &str,
        scopes: &[String],
        open_url: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<ZeroizedCredentials, McpOauthError> {
        let err = McpOauthError::Authorization;
        let callback = OauthCallbackPoller::bind().map_err(err)?;
        let client = self.client.clone();
        let discovery = OauthDiscovery { client };
        let protected = discovery.discover_protected(resource_url).map_err(err)?;
        let issuer = protected
            .authorization_servers
            .first()
            .ok_or(McpOauthError::MissingAuthorizationServer)?;
        let authorization = discovery.discover_authorization(issuer).map_err(err)?;
        let redirect = &callback.redirect;
        let registration = discovery.register(&authorization, redirect).map_err(err)?;
        let verifier = PkceVerifier(format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        ));
        let challenge = verifier.challenge();
        let state = uuid::Uuid::new_v4().simple().to_string();
        let auth_url = discovery
            .authorization_url(
                &authorization,
                &registration,
                redirect,
                &challenge,
                &state,
                resource_url,
                scopes,
            )
            .map_err(err)?;
        open_url(auth_url.as_str()).map_err(err)?;
        let redirect_uri = callback.redirect.clone();
        let code = OauthCallbackPoller::from(callback)
            .wait(&state)
            .map_err(err)?;
        let tokens = OauthTokenClient {
            client: self.client.clone(),
        };
        let token = tokens
            .exchange(
                &authorization.token_endpoint,
                &registration,
                &code,
                &verifier.0,
                &redirect_uri,
                resource_url,
            )
            .map_err(err)?;
        Ok(ZeroizedCredentials(McpOauthCredentials {
            account: None,
            token_endpoint: authorization.token_endpoint,
            client_id: registration.client_id,
            client_secret: registration.client_secret,
            access_token: token.access_token,
            refresh_token: token.refresh_token,
            expires_at: McpOauthCredentials::expires_at(token.expires_in),
            scope: token.scope.unwrap_or_else(|| scopes.join(" ")),
            resource: resource_url.to_string(),
        }))
    }

    fn resolve_target<'a>(
        &self,
        servers: &'a [McpResolvedServer],
        server_id: &str,
    ) -> Result<(&'a str, &'a [String]), McpOauthError> {
        let Some(server) = servers.iter().find(|server| server.id == server_id) else {
            return Err(McpOauthError::ServerNotFound(server_id.to_string()));
        };
        if !server.trusted {
            return Err(McpOauthError::ServerUntrusted(server_id.to_string()));
        }
        server
            .spec
            .oauth_config()
            .ok_or_else(|| McpOauthError::NotConfiguredForOauth(server_id.to_string()))
    }

    fn load_for(
        &self,
        storage: &McpOauthStorage,
        server_id: &str,
        resource_url: &str,
    ) -> Result<Option<ZeroizedCredentials>, McpOauthError> {
        let Some(raw) = storage.load(server_id).map_err(McpOauthError::Storage)? else {
            return Ok(None);
        };
        if !self.client.authorizes(&raw, resource_url) {
            return Err(McpOauthError::ResourceMismatch {
                server_id: server_id.into(),
                resource_url: resource_url.into(),
            });
        }
        Ok(Some(ZeroizedCredentials(raw)))
    }
}

impl McpOauthFlow {
    pub fn for_profile(profile: Profile, paths: ProfilePaths) -> Result<Self, McpOauthError> {
        Ok(Self {
            storage: McpOauthStorage::new(profile, paths),
            access: McpCredentialAccess::default(),
            client: OauthClient::new().map_err(McpOauthError::ClientInit)?,
        })
    }

    pub fn status(&self, server_id: &str, resource_url: &str) -> McpOauthStatus {
        let credentials = match self.storage.load(server_id) {
            Ok(Some(raw)) => ZeroizedCredentials(raw),
            Ok(None) => return McpOauthStatus::Missing,
            Err(_) => return McpOauthStatus::Unreadable,
        };
        if !self.client.authorizes(&credentials.0, resource_url) {
            McpOauthStatus::ResourceMismatch
        } else if credentials.0.expires_soon() {
            McpOauthStatus::Expired
        } else {
            McpOauthStatus::Connected
        }
    }

    pub fn logout(&self, server_id: &str) -> Result<(), McpOauthError> {
        self.access
            .write(|| self.storage.remove(server_id))
            .map_err(|error| McpOauthError::Storage(error.to_string()))
    }

    pub fn authorize_resolved(
        &self,
        servers: &[McpResolvedServer],
        server_id: &str,
        open_url: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), McpOauthError> {
        let client = self.client.clone();
        let authorizer = McpOauthAuthorizer { client };
        let (url, scopes) = authorizer.resolve_target(servers, server_id)?;
        let credentials = authorizer.authorize(url, scopes, open_url)?;
        self.access
            .write(|| self.storage.store(server_id, &credentials.0))
            .map_err(|error| McpOauthError::Storage(error.to_string()))
    }

    pub fn access_token(
        &self,
        server_id: &str,
        resource_url: &str,
        force_refresh: bool,
    ) -> Result<String, McpOauthError> {
        let authorizer = McpOauthAuthorizer {
            client: self.client.clone(),
        };
        let read = || {
            self.access
                .read(|| authorizer.load_for(&self.storage, server_id, resource_url))
                .map_err(McpOauthError::from)
        };
        let current = read()?.ok_or_else(|| McpOauthError::NotAuthenticated(server_id.into()))?;
        let usable = |c: &ZeroizedCredentials| {
            (!force_refresh && !c.0.expires_soon() && !c.0.access_token.is_empty())
                .then(|| c.0.access_token.clone())
        };
        if let Some(token) = usable(&current) {
            return Ok(token);
        }
        let removed = || McpOauthError::CredentialsRemoved(server_id.to_string());
        let refresh = || {
            let latest = read()?.ok_or_else(removed)?;
            if let Some(token) = usable(&latest) {
                return Ok(token);
            }
            let mut refreshed = ZeroizedCredentials(latest.0.clone());
            let client = self.client.clone();
            OauthTokenClient { client }
                .refresh(&mut refreshed.0)
                .map_err(McpOauthError::Authorization)?;
            let commit = || -> Result<String, McpOauthError> {
                let stored = authorizer
                    .load_for(&self.storage, server_id, resource_url)?
                    .ok_or_else(removed)?;
                if stored.0 != latest.0 && !stored.0.access_token.is_empty() {
                    return Ok(stored.0.access_token.clone());
                }
                self.storage
                    .store(server_id, &refreshed.0)
                    .map_err(McpOauthError::Storage)?;
                Ok(refreshed.0.access_token.clone())
            };
            self.access.write(commit).map_err(McpOauthError::from)
        };
        self.access.refresh(refresh).map_err(McpOauthError::from)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    impl McpOauthFlow {
        pub(crate) fn for_loopback_test(profile_dir: PathBuf, profile_name: String) -> Self {
            let profile = Profile::named(&profile_name);
            let paths = ProfilePaths::at(profile.clone(), profile_dir);
            let mut flow = Self::for_profile(profile, paths).unwrap();
            flow.client.allow_loopback_http = true;
            flow
        }

        pub(crate) fn store_credentials(
            &self,
            server_id: &str,
            credentials: &McpOauthCredentials,
        ) -> Result<(), String> {
            self.storage.store(server_id, credentials)
        }

        pub(crate) fn load_credentials(
            &self,
            server_id: &str,
        ) -> Result<Option<McpOauthCredentials>, String> {
            self.storage.load(server_id)
        }
    }

    #[test]
    fn two_servers_sharing_one_remote_url_maintain_isolated_tokens_and_refresh() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let server_thread = std::thread::spawn(move || {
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
        let flow = McpOauthFlow::for_loopback_test(dir.path().to_path_buf(), "test".into());
        for (id, token, refresh) in [
            ("linear-vmx", "tok-vmx-1", "refresh-vmx"),
            ("linear-mistral", "tok-mistral-1", "refresh-mistral"),
        ] {
            flow.storage
                .store(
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
                )
                .unwrap();
        }

        assert_eq!(
            flow.status("linear-vmx", &resource),
            McpOauthStatus::Expired
        );
        let tok_vmx = flow.access_token("linear-vmx", &resource, false).unwrap();
        let tok_mistral = flow
            .access_token("linear-mistral", &resource, false)
            .unwrap();
        assert_eq!(tok_vmx, "tok-vmx-2");
        assert_eq!(tok_mistral, "tok-mistral-2");
        assert_eq!(
            flow.status("linear-vmx", &resource),
            McpOauthStatus::Connected
        );

        flow.logout("linear-mistral").unwrap();
        assert_eq!(
            flow.status("linear-mistral", &resource),
            McpOauthStatus::Missing
        );
        assert_eq!(
            flow.access_token("linear-vmx", &resource, false).unwrap(),
            "tok-vmx-2"
        );
        server_thread.join().unwrap();
    }
}
