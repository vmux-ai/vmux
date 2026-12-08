#[cfg(test)]
use std::path::PathBuf;

use vmux_profile::mcp_credentials::{
    McpCredentialAccess, McpCredentialStorage, McpOauthCredentials,
};
use vmux_profile::{Profile, ProfilePaths};
use zeroize::Zeroize;

use crate::driver::oauth::{OauthCallbackDriver, OauthTransport, OauthTransportOps};

struct ResolvedOauthTarget<'a>(&'a crate::McpResolveResult);

impl<'a> ResolvedOauthTarget<'a> {
    fn lookup(&self, server_id: &str) -> Result<(&'a str, &'a [String]), String> {
        let server = self
            .0
            .servers
            .iter()
            .find(|server| server.id == server_id)
            .ok_or_else(|| format!("MCP server not found: {server_id}"))?;
        if !server.trusted {
            return Err(format!(
                "MCP server \"{server_id}\" is untrusted; trust it before authenticating"
            ));
        }
        server
            .spec
            .oauth_config()
            .ok_or_else(|| format!("MCP server \"{server_id}\" is not configured for OAuth"))
    }
}

pub struct McpOauthFlow {
    pub(crate) profile: Profile,
    pub(crate) paths: ProfilePaths,
    pub(crate) storage: McpCredentialStorage,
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
                if !OauthTransportOps(&self.transport).authorizes(&credentials.0, resource_url) {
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
        let (url, scopes) = ResolvedOauthTarget(resolved).lookup(server_id)?;
        self.authorize(server_id, url, scopes, open_url)
    }

    pub fn authorize(
        &self,
        server_id: &str,
        resource_url: &str,
        scopes: &[String],
        open_url: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        let callback = OauthCallbackDriver::bind()?;
        let protected = OauthTransportOps(&self.transport).discover_protected(resource_url)?;
        let issuer = protected
            .authorization_servers
            .first()
            .ok_or_else(|| "MCP server did not advertise an authorization server".to_string())?;
        let authorization = OauthTransportOps(&self.transport).discover_authorization(issuer)?;
        let registration =
            OauthTransportOps(&self.transport).register(&authorization, &callback.redirect)?;
        let verifier = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let challenge = OauthTransportOps::pkce_challenge(&verifier);
        let state = uuid::Uuid::new_v4().simple().to_string();
        let auth_url = OauthTransportOps(&self.transport).authorization_url(
            &authorization,
            &registration,
            &callback.redirect,
            &challenge,
            &state,
            resource_url,
            scopes,
        )?;
        open_url(auth_url.as_str())?;
        let redirect_uri = callback.redirect.clone();
        let code = OauthCallbackDriver::wait(callback, &state)?;
        let token = OauthTransportOps(&self.transport).exchange(
            &authorization.token_endpoint,
            &registration,
            &code,
            &verifier,
            &redirect_uri,
            resource_url,
        )?;
        let credentials = ZeroizedCredentials(McpOauthCredentials {
            account: None,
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
            OauthTransportOps(&self.transport).refresh(&mut refreshed.0)?;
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
        if !OauthTransportOps(&self.transport).authorizes(&credentials.0, resource_url) {
            return Err(format!(
                "stored OAuth credentials for \"{server_id}\" do not match {resource_url}"
            ));
        }
        Ok(Some(credentials))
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
