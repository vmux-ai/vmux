use std::path::PathBuf;

use ring::digest::{SHA256, digest};
use vmux_profile::mcp_credentials::{
    McpCredentialAccess, McpCredentialStorage, McpOauthCredentials,
};
use vmux_profile::safe_storage::SafeStorageName;
use vmux_profile::{Profile, ProfilePaths};
use zeroize::Zeroize;

use crate::driver::oauth::OauthTransport;

pub struct McpOauthFlow {
    profile: Profile,
    paths: ProfilePaths,
    storage: McpCredentialStorage,
    access: McpCredentialAccess,
    transport: OauthTransport,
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

impl McpOauthFlow {
    pub fn for_profile(profile: Profile, paths: ProfilePaths) -> Result<Self, String> {
        let transport = OauthTransport::new()?;
        Ok(Self {
            storage: McpCredentialStorage::at(profile.clone(), paths.clone()),
            profile,
            paths,
            access: McpCredentialAccess::default(),
            transport,
        })
    }

    pub fn status(&self, server_id: &str, resource_url: &str) -> McpOauthStatus {
        match self.load_credentials(server_id) {
            Ok(Some(credentials)) => {
                let credentials = ZeroizedCredentials(credentials);
                if !self.transport.authorizes(&credentials.0, resource_url) {
                    McpOauthStatus::ResourceMismatch
                } else if credentials.0.expires_soon() {
                    McpOauthStatus::Expired
                } else {
                    McpOauthStatus::Connected
                }
            }
            Ok(None) => McpOauthStatus::Missing,
            Err(_) => McpOauthStatus::Unreadable,
        }
    }

    pub fn logout(&self, server_id: &str) -> Result<(), String> {
        self.access.write(|| self.remove_credentials(server_id))
    }

    pub fn authorize_resolved(
        &self,
        resolved: &crate::McpResolveResult,
        server_id: &str,
        open_url: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        let server = resolved
            .servers
            .iter()
            .find(|server| server.id == server_id)
            .ok_or_else(|| format!("MCP server not found: {server_id}"))?;
        let Some((url, scopes)) = server.spec.oauth_config() else {
            return Err(format!(
                "MCP server \"{server_id}\" is not configured for OAuth"
            ));
        };
        self.authorize(server_id, url, scopes, open_url)
    }

    pub fn authorize(
        &self,
        server_id: &str,
        resource_url: &str,
        scopes: &[String],
        open_url: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        let (listener, redirect_uri) = OauthTransport::bind_callback()?;
        let protected = self.transport.discover_protected(resource_url)?;
        let issuer = protected
            .authorization_servers
            .first()
            .ok_or_else(|| "MCP server did not advertise an authorization server".to_string())?;
        let authorization = self.transport.discover_authorization(issuer)?;
        let registration = self.transport.register(&authorization, &redirect_uri)?;
        let verifier = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let challenge = OauthTransport::base64_url(digest(&SHA256, verifier.as_bytes()).as_ref());
        let state = uuid::Uuid::new_v4().simple().to_string();
        let mut auth_url = self.transport.endpoint_url(
            &authorization.authorization_endpoint,
            "OAuth authorization endpoint",
        )?;
        auth_url
            .query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &registration.client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state)
            .append_pair("resource", resource_url);
        if !scopes.is_empty() {
            auth_url
                .query_pairs_mut()
                .append_pair("scope", &scopes.join(" "));
        }
        open_url(auth_url.as_str())?;
        let code = OauthTransport::wait_for_callback(listener, &state)?;
        let token = self.transport.exchange(
            &authorization.token_endpoint,
            &registration,
            &code,
            &verifier,
            &redirect_uri,
            resource_url,
        )?;
        let credentials = ZeroizedCredentials(McpOauthCredentials {
            token_endpoint: authorization.token_endpoint,
            client_id: registration.client_id,
            client_secret: registration.client_secret,
            access_token: token.access_token,
            refresh_token: token.refresh_token,
            expires_at: McpOauthCredentials::expires_at(token.expires_in),
            scope: token.scope.unwrap_or_else(|| scopes.join(" ")),
            resource: resource_url.to_string(),
        });
        self.access
            .write(|| self.store_credentials(server_id, &credentials.0))
    }

    pub fn access_token(
        &self,
        server_id: &str,
        resource_url: &str,
        force_refresh: bool,
    ) -> Result<String, String> {
        let current = self
            .access
            .read(|| self.load_for(server_id, resource_url))?;
        let Some(current) = current else {
            return Err(format!(
                "MCP server \"{server_id}\" is not authenticated; run `vmux tools mcp auth {server_id}`"
            ));
        };
        if !force_refresh && !current.0.expires_soon() && !current.0.access_token.is_empty() {
            return Ok(current.0.access_token.clone());
        }
        self.access.refresh(|| {
            let latest = self
                .access
                .read(|| self.load_for(server_id, resource_url))?
                .ok_or_else(|| format!("MCP server \"{server_id}\" credentials removed"))?;
            if !force_refresh && !latest.0.expires_soon() && !latest.0.access_token.is_empty() {
                return Ok(latest.0.access_token.clone());
            }
            let mut refreshed = ZeroizedCredentials(latest.0.clone());
            self.transport.refresh(&mut refreshed.0)?;
            self.access.write(|| {
                let stored = self
                    .load_for(server_id, resource_url)?
                    .ok_or_else(|| format!("MCP server \"{server_id}\" credentials removed"))?;
                if stored.0 != latest.0 && !stored.0.access_token.is_empty() {
                    return Ok(stored.0.access_token.clone());
                }
                self.store_credentials(server_id, &refreshed.0)?;
                Ok(refreshed.0.access_token.clone())
            })
        })
    }

    fn load_for(
        &self,
        server_id: &str,
        resource_url: &str,
    ) -> Result<Option<ZeroizedCredentials>, String> {
        let Some(credentials) = self.load_credentials(server_id)? else {
            return Ok(None);
        };
        let credentials = ZeroizedCredentials(credentials);
        if !self.transport.authorizes(&credentials.0, resource_url) {
            return Err(format!(
                "stored OAuth credentials for \"{server_id}\" do not match {resource_url}"
            ));
        }
        Ok(Some(credentials))
    }

    fn is_desktop_only_error(error: &str) -> bool {
        error.contains("only available to the desktop process")
    }

    fn fallback_path(&self, server_id: &str) -> PathBuf {
        let account = format!("{}:{server_id}", self.profile);
        self.paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(&account)))
    }

    fn read_fallback(&self, server_id: &str) -> Result<Option<McpOauthCredentials>, String> {
        match crate::driver::fs::LocalFs::read(&self.fallback_path(server_id)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|err| err.to_string()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    pub(crate) fn load_credentials(
        &self,
        server_id: &str,
    ) -> Result<Option<McpOauthCredentials>, String> {
        match self.storage.load(server_id) {
            Ok(Some(value)) => Ok(Some(value)),
            Ok(None) => self.read_fallback(server_id),
            Err(error) if Self::is_desktop_only_error(&error) => self.read_fallback(server_id),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn store_credentials(
        &self,
        server_id: &str,
        credentials: &McpOauthCredentials,
    ) -> Result<(), String> {
        match self.storage.store(server_id, credentials) {
            Ok(()) => Ok(()),
            Err(error) if Self::is_desktop_only_error(&error) => {
                let path = self.fallback_path(server_id);
                let bytes = serde_json::to_vec(credentials).map_err(|err| err.to_string())?;
                crate::driver::fs::LocalFs::write_private(&path, &bytes)
            }
            Err(error) => Err(error),
        }
    }

    fn remove_credentials(&self, server_id: &str) -> Result<(), String> {
        let primary = match self.storage.remove(server_id) {
            Ok(()) => Ok(()),
            Err(error) if Self::is_desktop_only_error(&error) => Ok(()),
            Err(error) => Err(error),
        };
        let fallback = match crate::driver::fs::LocalFs::remove_file(&self.fallback_path(server_id))
        {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.to_string()),
        };
        primary.and(fallback)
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
            flow.transport.allow_loopback_http = true;
            flow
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
            flow.store_credentials(
                id,
                &McpOauthCredentials {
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
