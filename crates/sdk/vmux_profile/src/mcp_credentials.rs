use std::fmt::{self, Debug, Formatter};

pub use access::{
    McpCredentialAccess, McpCredentialAccessError, McpCredentialRead, McpCredentialRefresh,
    McpCredentialRevision, McpCredentialRevisionCheck, McpCredentialStableRevision,
    McpCredentialTransaction, McpCredentialTransactionFuture, McpCredentialWrite,
};
use serde::{Deserialize, Serialize};
pub use storage::{
    McpCredentialStorage, McpCredentialStorageError, McpCredentialsLoaded, McpCredentialsRemoved,
    McpCredentialsStored,
};
use vmux_time::{UnixEpoch, WallClock};

mod access;
mod storage;

const DEFAULT_TOKEN_LIFETIME_SECS: u64 = 3600;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpOauthCredentials {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub token_endpoint: String,
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_at: i64,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub resource: String,
}

impl Debug for McpOauthCredentials {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpOauthCredentials")
            .field("token_endpoint", &self.token_endpoint)
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("access_token", &"[REDACTED]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("expires_at", &self.expires_at)
            .field("scope", &self.scope)
            .field("resource", &self.resource)
            .finish()
    }
}

pub struct McpTokenExpiringSoon(pub bool);

impl From<&McpOauthCredentials> for McpTokenExpiringSoon {
    fn from(credentials: &McpOauthCredentials) -> Self {
        Self(
            credentials.expires_at != 0
                && credentials.expires_at <= UnixEpoch::from(WallClock).secs + 60,
        )
    }
}

pub struct McpTokenExpiry(pub i64);

impl From<Option<u64>> for McpTokenExpiry {
    fn from(expires_in: Option<u64>) -> Self {
        let lifetime = expires_in.unwrap_or(DEFAULT_TOKEN_LIFETIME_SECS);
        let lifetime = i64::try_from(lifetime).unwrap_or(i64::MAX);
        Self(UnixEpoch::from(WallClock).secs.saturating_add(lifetime))
    }
}

pub struct McpResourceAuthorized(pub bool);

impl From<(&McpOauthCredentials, &str)> for McpResourceAuthorized {
    fn from((credentials, resource): (&McpOauthCredentials, &str)) -> Self {
        let Ok(stored) = url::Url::parse(&credentials.resource) else {
            return Self(false);
        };
        let Ok(requested) = url::Url::parse(resource) else {
            return Self(false);
        };
        Self(stored.scheme() == "https" && requested.scheme() == "https" && stored == requested)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_keeps_tokens_with_more_than_a_minute_left() {
        let credentials = McpOauthCredentials {
            expires_at: UnixEpoch::from(WallClock).secs + 61,
            ..McpOauthCredentials::default()
        };

        assert!(!McpTokenExpiringSoon::from(&credentials).0);
    }

    #[test]
    fn expiry_refreshes_tokens_with_a_minute_left() {
        let credentials = McpOauthCredentials {
            expires_at: UnixEpoch::from(WallClock).secs + 60,
            ..McpOauthCredentials::default()
        };

        assert!(McpTokenExpiringSoon::from(&credentials).0);
    }

    #[test]
    fn missing_expiry_uses_a_bounded_lifetime() {
        let before = UnixEpoch::from(WallClock).secs + DEFAULT_TOKEN_LIFETIME_SECS as i64;
        let expires_at = McpTokenExpiry::from(None).0;
        let after = UnixEpoch::from(WallClock).secs + DEFAULT_TOKEN_LIFETIME_SECS as i64;

        assert!((before..=after).contains(&expires_at));
    }

    #[test]
    fn oauth_credentials_only_authorize_the_registered_resource() {
        let credentials = McpOauthCredentials {
            resource: "https://mcp.linear.app/mcp".to_string(),
            ..McpOauthCredentials::default()
        };

        assert!(McpResourceAuthorized::from((&credentials, "https://mcp.linear.app/mcp")).0);
        assert!(McpResourceAuthorized::from((&credentials, "https://MCP.LINEAR.APP:443/mcp")).0);
        assert!(!McpResourceAuthorized::from((&credentials, "https://example.com/mcp")).0);
        assert!(!McpResourceAuthorized::from((&credentials, "http://mcp.linear.app/mcp")).0);
    }

    #[test]
    fn debug_output_redacts_secrets() {
        let credentials = McpOauthCredentials {
            client_secret: Some("client-secret".to_string()),
            access_token: "access-secret".to_string(),
            refresh_token: Some("refresh-secret".to_string()),
            ..McpOauthCredentials::default()
        };
        let debug = format!("{credentials:?}");

        assert!(!debug.contains("client-secret"));
        assert!(!debug.contains("access-secret"));
        assert!(!debug.contains("refresh-secret"));
    }
}
