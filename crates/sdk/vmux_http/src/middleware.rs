use std::fmt::Write;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use http::Method;
use vmux_ecs::time::{Clock, Instant};

use crate::HttpServerSet;

mod egress;
mod ingress;

pub struct MiddlewarePlugin;

impl Plugin for MiddlewarePlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<MiddlewareInstalled>() {
            return;
        }
        app.init_resource::<MiddlewareInstalled>()
            .init_resource::<Clock>()
            .configure_sets(
                Update,
                MiddlewareSet::Ingress
                    .after(HttpServerSet::Accept)
                    .before(HttpServerSet::Serve),
            )
            .configure_sets(
                Update,
                (MiddlewareSet::Egress, MiddlewareSet::Flush)
                    .chain()
                    .after(HttpServerSet::Serve)
                    .before(HttpServerSet::Reap),
            )
            .add_plugins((ingress::IngressPlugin, egress::EgressPlugin));
    }
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct MiddlewareInstalled;

#[vmux_ecs::system_set]
pub enum MiddlewareSet {
    Ingress,
    Egress,
    Flush,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteScope {
    pub path_prefix: String,
    pub methods: Vec<Method>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CorsPolicy {
    pub allowed_origins: Vec<String>,
    pub allowed_methods: Vec<Method>,
    pub allowed_headers: Vec<String>,
    pub exposed_headers: Vec<String>,
    pub allow_credentials: bool,
    pub max_age_secs: Option<u32>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CsrfPolicy {
    pub allowed_origins: Vec<String>,
    pub require_origin: bool,
    pub require_double_submit: bool,
    pub cookie_name: String,
    pub header_name: String,
    pub exempt_paths: Vec<String>,
}

impl Default for CsrfPolicy {
    fn default() -> Self {
        Self {
            allowed_origins: Vec::new(),
            require_origin: true,
            require_double_submit: false,
            cookie_name: String::from("vmux_csrf"),
            header_name: String::from("x-csrf-token"),
            exempt_paths: Vec::new(),
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct RateLimitPolicy {
    pub max_requests: u32,
    pub window: Duration,
    pub key_header: Option<String>,
    pub policy_id: String,
}

impl Default for RateLimitPolicy {
    fn default() -> Self {
        Self {
            max_requests: 60,
            window: Duration::from_secs(60),
            key_header: None,
            policy_id: String::new(),
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct RateLimitBucket {
    pub server: Entity,
    pub policy_id: String,
    pub key: String,
    pub window_start: Instant,
    pub hits: u32,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimitQuota {
    pub limit: u32,
    pub remaining: u32,
    pub reset_secs: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CookieSameSite {
    Strict,
    #[default]
    Lax,
    None,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SessionCookiePolicy {
    pub name: String,
    pub path: String,
    pub domain: Option<String>,
    pub max_age: Option<Duration>,
    pub http_only: bool,
    pub secure: bool,
    pub same_site: CookieSameSite,
}

impl Default for SessionCookiePolicy {
    fn default() -> Self {
        Self {
            name: String::from("vmux_session"),
            path: String::from("/"),
            domain: None,
            max_age: None,
            http_only: true,
            secure: true,
            same_site: CookieSameSite::Lax,
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SessionCookieValue {
    pub value: String,
    pub max_age_override: Option<Duration>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CacheControlPolicy {
    pub public: bool,
    pub no_cache: bool,
    pub no_store: bool,
    pub must_revalidate: bool,
    pub max_age: Option<Duration>,
    pub s_maxage: Option<Duration>,
    pub stale_while_revalidate: Option<Duration>,
    pub immutable: bool,
    pub enable_etag: bool,
}

impl Default for CacheControlPolicy {
    fn default() -> Self {
        Self {
            public: true,
            no_cache: false,
            no_store: false,
            must_revalidate: false,
            max_age: None,
            s_maxage: None,
            stale_while_revalidate: None,
            immutable: false,
            enable_etag: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionCookieHeader<'a> {
    pub policy: &'a SessionCookiePolicy,
    pub value: &'a str,
    pub max_age_override: Option<Duration>,
}

impl From<SessionCookieHeader<'_>> for String {
    fn from(header: SessionCookieHeader<'_>) -> Self {
        let policy = header.policy;
        let mut out = Self::new();
        for ch in policy.name.chars() {
            if !matches!(ch, '\r' | '\n' | ';' | '=') {
                out.push(ch);
            }
        }
        out.push('=');
        for ch in header.value.chars() {
            if !matches!(ch, '\r' | '\n' | ';') {
                out.push(ch);
            }
        }
        if !policy.path.is_empty() {
            out.push_str("; Path=");
            for ch in policy.path.chars() {
                if !matches!(ch, '\r' | '\n' | ';') {
                    out.push(ch);
                }
            }
        }
        if let Some(domain) = &policy.domain
            && !domain.is_empty()
        {
            out.push_str("; Domain=");
            for ch in domain.chars() {
                if !matches!(ch, '\r' | '\n' | ';') {
                    out.push(ch);
                }
            }
        }
        if let Some(max_age) = header.max_age_override.or(policy.max_age) {
            let _ = write!(out, "; Max-Age={}", max_age.as_secs());
        }
        if policy.http_only {
            out.push_str("; HttpOnly");
        }
        if policy.secure {
            out.push_str("; Secure");
        }
        let same_site = match policy.same_site {
            CookieSameSite::Strict => "Strict",
            CookieSameSite::Lax => "Lax",
            CookieSameSite::None => "None",
        };
        let _ = write!(out, "; SameSite={same_site}");
        out
    }
}

impl From<&CacheControlPolicy> for String {
    fn from(policy: &CacheControlPolicy) -> Self {
        if policy.no_store {
            return Self::from("no-store");
        }
        let mut parts = Vec::new();
        if policy.public {
            parts.push(Self::from("public"));
        } else {
            parts.push(Self::from("private"));
        }
        if policy.no_cache {
            parts.push(Self::from("no-cache"));
        }
        if let Some(max_age) = policy.max_age {
            parts.push(format!("max-age={}", max_age.as_secs()));
        }
        if let Some(s_maxage) = policy.s_maxage {
            parts.push(format!("s-maxage={}", s_maxage.as_secs()));
        }
        if let Some(swr) = policy.stale_while_revalidate {
            parts.push(format!("stale-while-revalidate={}", swr.as_secs()));
        }
        if policy.must_revalidate {
            parts.push(Self::from("must-revalidate"));
        }
        if policy.immutable {
            parts.push(Self::from("immutable"));
        }
        parts.join(", ")
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RouteMatch<'a>(
    pub(crate) &'a RouteScope,
    pub(crate) &'a Method,
    pub(crate) &'a str,
);

impl From<RouteMatch<'_>> for bool {
    fn from(RouteMatch(scope, method, path): RouteMatch<'_>) -> Self {
        let method_ok = scope.methods.is_empty() || scope.methods.contains(method);
        if !method_ok {
            return false;
        }
        let prefix = scope.path_prefix.as_str();
        if prefix.is_empty() || prefix == "/" {
            return true;
        }
        let normalized = prefix.trim_end_matches('/');
        if path == normalized {
            return true;
        }
        path.starts_with(normalized) && path.as_bytes().get(normalized.len()) == Some(&b'/')
    }
}

#[derive(Clone, Copy)]
pub(super) struct CorsOriginMatch<'a>(pub(super) &'a CorsPolicy, pub(super) &'a str);

impl From<CorsOriginMatch<'_>> for Option<String> {
    fn from(CorsOriginMatch(policy, origin): CorsOriginMatch<'_>) -> Self {
        if policy
            .allowed_origins
            .iter()
            .any(|allowed| allowed == origin)
        {
            return Some(origin.to_string());
        }
        if policy.allowed_origins.iter().any(|allowed| allowed == "*") {
            if policy.allow_credentials {
                return Some(origin.to_string());
            }
            return Some(String::from("*"));
        }
        None
    }
}
