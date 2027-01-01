use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use http::header::{
    ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS,
    ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_MAX_AGE, ACCESS_CONTROL_REQUEST_HEADERS,
    ACCESS_CONTROL_REQUEST_METHOD, COOKIE, ORIGIN, REFERER, RETRY_AFTER, VARY,
};
use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use vmux_ecs::time::{Clock, Instant};

use super::{
    CorsOriginMatch, CorsPolicy, CsrfPolicy, MiddlewareSet, RateLimitBucket, RateLimitPolicy,
    RateLimitQuota, RouteMatch, RouteScope,
};
use crate::{Call, Responder, Response};

const RATE_LIMIT_LIMIT: HeaderName = HeaderName::from_static("x-ratelimit-limit");
const RATE_LIMIT_REMAINING: HeaderName = HeaderName::from_static("x-ratelimit-remaining");
const RATE_LIMIT_RESET: HeaderName = HeaderName::from_static("x-ratelimit-reset");

pub(super) struct IngressPlugin;

impl Plugin for IngressPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                prune_buckets,
                check_cors_preflight,
                verify_csrf,
                enforce_rate_limits,
            )
                .chain()
                .in_set(MiddlewareSet::Ingress),
        );
    }
}

fn check_cors_preflight(
    servers: Query<&CorsPolicy, Without<RouteScope>>,
    routes: Query<(Option<&ChildOf>, &RouteScope, &CorsPolicy)>,
    mut requests: Populated<(&ChildOf, &Call, &mut Responder)>,
) {
    for (child_of, call, mut responder) in &mut requests {
        if responder.tx.is_none() || call.method != Method::OPTIONS {
            continue;
        }
        let Some(origin) = call.headers.get(ORIGIN).and_then(|v| v.to_str().ok()) else {
            continue;
        };
        let Some(req_method) = call
            .headers
            .get(ACCESS_CONTROL_REQUEST_METHOD)
            .and_then(|v| v.to_str().ok())
        else {
            continue;
        };
        let server = child_of.parent();
        let target_method = req_method.parse::<Method>().unwrap_or(Method::OPTIONS);
        let path = call.uri.path();
        let policy = routes
            .iter()
            .filter(|(parent, scope, _)| {
                parent.is_none_or(|p| p.parent() == server)
                    && (bool::from(RouteMatch(scope, &target_method, path))
                        || bool::from(RouteMatch(scope, &call.method, path)))
            })
            .max_by_key(|(_, scope, _)| scope.path_prefix.len())
            .map(|(_, _, policy)| policy)
            .or_else(|| servers.get(server).ok());
        let Some(policy) = policy else {
            continue;
        };
        let response = Response::from(CorsPreflight(policy, origin, req_method, &call.headers));
        if let Some(tx) = responder.tx.take() {
            let _ = tx.send(response);
        }
    }
}

fn verify_csrf(
    servers: Query<&CsrfPolicy, Without<RouteScope>>,
    routes: Query<(Option<&ChildOf>, &RouteScope, &CsrfPolicy)>,
    mut requests: Populated<(&ChildOf, &Call, &mut Responder)>,
) {
    for (child_of, call, mut responder) in &mut requests {
        if responder.tx.is_none()
            || !matches!(
                call.method,
                Method::POST | Method::PUT | Method::PATCH | Method::DELETE
            )
        {
            continue;
        }
        let server = child_of.parent();
        let policy = routes
            .iter()
            .filter(|(parent, scope, _)| {
                parent.is_none_or(|p| p.parent() == server)
                    && bool::from(RouteMatch(scope, &call.method, call.uri.path()))
            })
            .max_by_key(|(_, scope, _)| scope.path_prefix.len())
            .map(|(_, _, policy)| policy)
            .or_else(|| servers.get(server).ok());
        let Some(policy) = policy else {
            continue;
        };
        let path = call.uri.path();
        if policy.exempt_paths.iter().any(|exempt| {
            let normalized = exempt.trim_end_matches('/');
            path == normalized
                || (path.starts_with(normalized)
                    && path.as_bytes().get(normalized.len()) == Some(&b'/'))
        }) {
            continue;
        }
        if !bool::from(CsrfCheck(policy, &call.headers))
            && let Some(tx) = responder.tx.take()
        {
            let _ = tx.send(Response::from((
                StatusCode::FORBIDDEN,
                "csrf verification failed",
            )));
        }
    }
}

fn enforce_rate_limits(
    clock: Res<Clock>,
    servers: Query<&RateLimitPolicy, Without<RouteScope>>,
    routes: Query<(Option<&ChildOf>, &RouteScope, &RateLimitPolicy)>,
    mut buckets: Query<&mut RateLimitBucket>,
    mut requests: Populated<(Entity, &ChildOf, &Call, &mut Responder)>,
    mut commands: Commands,
) {
    let now = Instant::from(&*clock);
    let mut created: Vec<RateLimitBucket> = Vec::new();
    for (entity, child_of, call, mut responder) in &mut requests {
        if responder.tx.is_none() {
            continue;
        }
        let server = child_of.parent();
        let policy = routes
            .iter()
            .filter(|(parent, scope, _)| {
                parent.is_none_or(|p| p.parent() == server)
                    && bool::from(RouteMatch(scope, &call.method, call.uri.path()))
            })
            .max_by_key(|(_, scope, _)| scope.path_prefix.len())
            .map(|(_, _, policy)| policy)
            .or_else(|| servers.get(server).ok());
        let Some(policy) = policy else {
            continue;
        };
        let key = String::from(RateLimitKey(policy, call));
        let window = policy.window.max(Duration::from_secs(1));
        let decision = if let Some(mut bucket) = buckets
            .iter_mut()
            .find(|b| b.server == server && b.policy_id == policy.policy_id && b.key == key)
        {
            if now.saturating_duration_since(bucket.window_start) >= window {
                bucket.window_start = now;
                bucket.hits = 0;
            }
            let remaining =
                window.saturating_sub(now.saturating_duration_since(bucket.window_start));
            let reset_secs = u64::from(CeilingSeconds(remaining));
            if bucket.hits >= policy.max_requests {
                Err(reset_secs)
            } else {
                bucket.hits = bucket.hits.saturating_add(1);
                Ok(RateLimitQuota {
                    limit: policy.max_requests,
                    remaining: policy.max_requests.saturating_sub(bucket.hits),
                    reset_secs,
                })
            }
        } else if let Some(bucket) = created
            .iter_mut()
            .find(|b| b.server == server && b.policy_id == policy.policy_id && b.key == key)
        {
            let reset_secs = u64::from(CeilingSeconds(window));
            if bucket.hits >= policy.max_requests {
                Err(reset_secs)
            } else {
                bucket.hits = bucket.hits.saturating_add(1);
                Ok(RateLimitQuota {
                    limit: policy.max_requests,
                    remaining: policy.max_requests.saturating_sub(bucket.hits),
                    reset_secs,
                })
            }
        } else if policy.max_requests == 0 {
            Err(u64::from(CeilingSeconds(window)))
        } else {
            created.push(RateLimitBucket {
                server,
                policy_id: policy.policy_id.clone(),
                key,
                window_start: now,
                hits: 1,
            });
            Ok(RateLimitQuota {
                limit: policy.max_requests,
                remaining: policy.max_requests.saturating_sub(1),
                reset_secs: u64::from(CeilingSeconds(window)),
            })
        };
        match decision {
            Ok(quota) => {
                commands.entity(entity).insert(quota);
            }
            Err(retry_after) => {
                if let Some(tx) = responder.tx.take() {
                    let _ = tx.send(Response::from(RateLimitRejected(
                        policy.max_requests,
                        retry_after,
                    )));
                }
            }
        }
    }
    for bucket in created {
        commands.spawn(bucket);
    }
}

fn prune_buckets(
    clock: Res<Clock>,
    servers: Query<(Entity, &RateLimitPolicy), Without<RouteScope>>,
    routes: Query<(Option<&ChildOf>, &RateLimitPolicy), With<RouteScope>>,
    buckets: Populated<(Entity, &RateLimitBucket)>,
    mut commands: Commands,
) {
    let now = Instant::from(&*clock);
    for (entity, bucket) in &buckets {
        let mut max_window: Option<Duration> = None;
        for (server_entity, policy) in &servers {
            if server_entity == bucket.server && policy.policy_id == bucket.policy_id {
                let w = policy.window.max(Duration::from_secs(1));
                max_window = Some(max_window.map_or(w, |cur| cur.max(w)));
            }
        }
        for (parent, policy) in &routes {
            if parent.is_none_or(|p| p.parent() == bucket.server)
                && policy.policy_id == bucket.policy_id
            {
                let w = policy.window.max(Duration::from_secs(1));
                max_window = Some(max_window.map_or(w, |cur| cur.max(w)));
            }
        }
        let expired = match max_window {
            Some(window) => now.saturating_duration_since(bucket.window_start) >= window,
            None => true,
        };
        if expired {
            commands.entity(entity).try_despawn();
        }
    }
}

#[derive(Clone, Copy)]
struct CorsPreflight<'a>(&'a CorsPolicy, &'a str, &'a str, &'a HeaderMap);

impl From<CorsPreflight<'_>> for Response {
    fn from(CorsPreflight(policy, origin, req_method, headers): CorsPreflight<'_>) -> Self {
        let Some(allow_origin) = Option::<String>::from(CorsOriginMatch(policy, origin)) else {
            return Self::from((StatusCode::FORBIDDEN, "origin not allowed"));
        };
        let method_allowed = if policy.allowed_methods.is_empty() {
            matches!(
                req_method,
                "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS"
            )
        } else {
            policy
                .allowed_methods
                .iter()
                .any(|m| m.as_str().eq_ignore_ascii_case(req_method))
        };
        if !method_allowed {
            return Self::from((StatusCode::FORBIDDEN, "method not allowed"));
        }
        let requested_headers = headers
            .get(ACCESS_CONTROL_REQUEST_HEADERS)
            .and_then(|v| v.to_str().ok());
        if let Some(requested) = requested_headers
            && !policy.allowed_headers.is_empty()
            && !policy.allowed_headers.iter().any(|h| h == "*")
        {
            let all_allowed = requested.split(',').map(str::trim).all(|h| {
                h.is_empty()
                    || policy
                        .allowed_headers
                        .iter()
                        .any(|allowed| allowed.eq_ignore_ascii_case(h))
            });
            if !all_allowed {
                return Self::from((StatusCode::FORBIDDEN, "header not allowed"));
            }
        }
        let allow_methods = if policy.allowed_methods.is_empty() {
            String::from("GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS")
        } else {
            policy
                .allowed_methods
                .iter()
                .map(Method::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut response = Self::from(StatusCode::NO_CONTENT);
        if let Ok(value) = HeaderValue::from_str(&allow_origin) {
            response.headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, value);
        }
        if let Ok(value) = HeaderValue::from_str(&allow_methods) {
            response.headers.insert(ACCESS_CONTROL_ALLOW_METHODS, value);
        }
        response.headers.insert(
            VARY,
            HeaderValue::from_static(
                "Origin, Access-Control-Request-Method, Access-Control-Request-Headers",
            ),
        );
        if !policy.allowed_headers.is_empty() {
            if let Ok(value) = HeaderValue::from_str(&policy.allowed_headers.join(", ")) {
                response.headers.insert(ACCESS_CONTROL_ALLOW_HEADERS, value);
            }
        } else if let Some(requested) = requested_headers
            && let Ok(value) = HeaderValue::from_str(requested)
        {
            response.headers.insert(ACCESS_CONTROL_ALLOW_HEADERS, value);
        }
        if policy.allow_credentials {
            response.headers.insert(
                ACCESS_CONTROL_ALLOW_CREDENTIALS,
                HeaderValue::from_static("true"),
            );
        }
        if let Some(max_age) = policy.max_age_secs
            && let Ok(value) = HeaderValue::from_str(&max_age.to_string())
        {
            response.headers.insert(ACCESS_CONTROL_MAX_AGE, value);
        }
        response
    }
}

#[derive(Clone, Copy)]
struct RateLimitRejected(u32, u64);

impl From<RateLimitRejected> for Response {
    fn from(RateLimitRejected(limit, retry_after): RateLimitRejected) -> Self {
        let mut response = Self::from((StatusCode::TOO_MANY_REQUESTS, "rate limit exceeded"));
        if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
            response.headers.insert(RETRY_AFTER, value.clone());
            response.headers.insert(RATE_LIMIT_RESET, value);
        }
        if let Ok(value) = HeaderValue::from_str(&limit.to_string()) {
            response.headers.insert(RATE_LIMIT_LIMIT, value);
        }
        response
            .headers
            .insert(RATE_LIMIT_REMAINING, HeaderValue::from_static("0"));
        response
    }
}

#[derive(Clone, Copy)]
struct CeilingSeconds(Duration);

impl From<CeilingSeconds> for u64 {
    fn from(CeilingSeconds(duration): CeilingSeconds) -> Self {
        let secs = duration.as_secs();
        let rounded = if duration.subsec_nanos() > 0 {
            secs.saturating_add(1)
        } else {
            secs
        };
        rounded.max(1)
    }
}

#[derive(Clone, Copy)]
struct RateLimitKey<'a>(&'a RateLimitPolicy, &'a Call);

impl From<RateLimitKey<'_>> for String {
    fn from(RateLimitKey(policy, call): RateLimitKey<'_>) -> Self {
        if let Some(header_name) = &policy.key_header
            && let Some(raw) = call
                .headers
                .get(header_name.as_str())
                .and_then(|v| v.to_str().ok())
        {
            let first = raw.split(',').next().map(str::trim).unwrap_or("");
            if !first.is_empty() {
                return first.to_string();
            }
        }
        if let Some(remote) = call.remote_addr {
            return remote.ip().to_string();
        }
        Self::from("anonymous")
    }
}

#[derive(Clone, Copy)]
struct CsrfCheck<'a>(&'a CsrfPolicy, &'a HeaderMap);

impl From<CsrfCheck<'_>> for bool {
    fn from(CsrfCheck(policy, headers): CsrfCheck<'_>) -> Self {
        let check_origin = policy.require_origin || !policy.allowed_origins.is_empty();
        if check_origin {
            let extracted = headers
                .get(ORIGIN)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    headers
                        .get(REFERER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|referer| Option::<String>::from(OriginFromUrl(referer)))
                });
            let Some(origin) = extracted else {
                return false;
            };
            if !policy.allowed_origins.is_empty()
                && !policy
                    .allowed_origins
                    .iter()
                    .any(|allowed| allowed == &origin)
            {
                return false;
            }
        }
        if policy.require_double_submit {
            let header_token = headers
                .get(policy.header_name.as_str())
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let cookie_token = Option::<&str>::from(CookieLookup(headers, &policy.cookie_name))
                .filter(|s| !s.is_empty());
            let (Some(header_token), Some(cookie_token)) = (header_token, cookie_token) else {
                return false;
            };
            if header_token.len() != cookie_token.len() {
                return false;
            }
            let diff = header_token
                .bytes()
                .zip(cookie_token.bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b));
            if diff != 0 {
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Copy)]
struct OriginFromUrl<'a>(&'a str);

impl From<OriginFromUrl<'_>> for Option<String> {
    fn from(OriginFromUrl(url): OriginFromUrl<'_>) -> Self {
        let (scheme, rest) = url.split_once("://")?;
        if scheme.is_empty() {
            return None;
        }
        let authority = rest.split(['/', '?', '#']).next()?;
        if authority.is_empty() {
            return None;
        }
        Some(format!("{scheme}://{authority}"))
    }
}

#[derive(Clone, Copy)]
struct CookieLookup<'a>(&'a HeaderMap, &'a str);

impl<'a> From<CookieLookup<'a>> for Option<&'a str> {
    fn from(CookieLookup(headers, name): CookieLookup<'a>) -> Self {
        for value in headers.get_all(COOKIE) {
            let Ok(raw) = value.to_str() else {
                continue;
            };
            for part in raw.split(';') {
                let Some((k, v)) = part.trim().split_once('=') else {
                    continue;
                };
                if k.trim() == name {
                    return Some(v.trim());
                }
            }
        }
        None
    }
}
