use std::mem;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bytes::Bytes;
use http::header::{
    ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_EXPOSE_HEADERS,
    CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE, ETAG, IF_NONE_MATCH, ORIGIN, SET_COOKIE, VARY,
};
use http::{HeaderName, HeaderValue, Method, StatusCode};

use super::{
    CacheControlPolicy, CorsOriginMatch, CorsPolicy, MiddlewareSet, RateLimitQuota, RouteMatch,
    RouteScope, SessionCookieHeader, SessionCookiePolicy, SessionCookieValue,
};
use crate::cache::{EtagMatches, ResponseEtag};
use crate::{HttpCall, HttpResponder, HttpResponse, OutboundResponse};

const RATE_LIMIT_LIMIT: HeaderName = HeaderName::from_static("x-ratelimit-limit");
const RATE_LIMIT_REMAINING: HeaderName = HeaderName::from_static("x-ratelimit-remaining");
const RATE_LIMIT_RESET: HeaderName = HeaderName::from_static("x-ratelimit-reset");

pub(super) struct EgressPlugin;

impl Plugin for EgressPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                apply_cors_headers,
                attach_session_cookie,
                attach_rate_limit_headers,
                apply_cache_control,
            )
                .chain()
                .in_set(MiddlewareSet::Egress),
        )
        .add_systems(Update, flush_outbound.in_set(MiddlewareSet::Flush));
    }
}

fn apply_cors_headers(
    servers: Query<&CorsPolicy, Without<RouteScope>>,
    routes: Query<(Option<&ChildOf>, &RouteScope, &CorsPolicy)>,
    mut responses: Populated<(&ChildOf, &HttpCall, &mut OutboundResponse)>,
) {
    for (child_of, call, mut outbound) in &mut responses {
        let Some(origin) = call.headers.get(ORIGIN).and_then(|v| v.to_str().ok()) else {
            continue;
        };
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
        let Some(allow_origin) = Option::<String>::from(CorsOriginMatch(policy, origin)) else {
            continue;
        };
        if let Ok(value) = HeaderValue::from_str(&allow_origin) {
            outbound
                .0
                .headers
                .insert(ACCESS_CONTROL_ALLOW_ORIGIN, value);
        }
        if policy.allow_credentials {
            outbound.0.headers.insert(
                ACCESS_CONTROL_ALLOW_CREDENTIALS,
                HeaderValue::from_static("true"),
            );
        }
        if !policy.exposed_headers.is_empty()
            && let Ok(value) = HeaderValue::from_str(&policy.exposed_headers.join(", "))
        {
            outbound
                .0
                .headers
                .insert(ACCESS_CONTROL_EXPOSE_HEADERS, value);
        }
        if allow_origin != "*" {
            outbound
                .0
                .headers
                .append(VARY, HeaderValue::from_static("Origin"));
        }
    }
}

fn attach_session_cookie(
    servers: Query<&SessionCookiePolicy, Without<RouteScope>>,
    routes: Query<(Option<&ChildOf>, &RouteScope, &SessionCookiePolicy)>,
    mut responses: Populated<(
        &ChildOf,
        &HttpCall,
        &SessionCookieValue,
        &mut OutboundResponse,
    )>,
) {
    for (child_of, call, cookie_value, mut outbound) in &mut responses {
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
        let formatted = String::from(SessionCookieHeader {
            policy,
            value: &cookie_value.value,
            max_age_override: cookie_value.max_age_override,
        });
        if let Ok(header_value) = HeaderValue::from_str(&formatted) {
            outbound.0.headers.append(SET_COOKIE, header_value);
        }
    }
}

fn attach_rate_limit_headers(mut responses: Populated<(&RateLimitQuota, &mut OutboundResponse)>) {
    for (quota, mut outbound) in &mut responses {
        if let Ok(limit) = HeaderValue::from_str(&quota.limit.to_string()) {
            outbound.0.headers.insert(RATE_LIMIT_LIMIT, limit);
        }
        if let Ok(remaining) = HeaderValue::from_str(&quota.remaining.to_string()) {
            outbound.0.headers.insert(RATE_LIMIT_REMAINING, remaining);
        }
        if let Ok(reset) = HeaderValue::from_str(&quota.reset_secs.to_string()) {
            outbound.0.headers.insert(RATE_LIMIT_RESET, reset);
        }
    }
}

fn apply_cache_control(
    servers: Query<&CacheControlPolicy, Without<RouteScope>>,
    routes: Query<(Option<&ChildOf>, &RouteScope, &CacheControlPolicy)>,
    mut responses: Populated<(&ChildOf, &HttpCall, &mut OutboundResponse)>,
) {
    for (child_of, call, mut outbound) in &mut responses {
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
        if !outbound.0.headers.contains_key(CACHE_CONTROL) {
            let directive = String::from(policy);
            if let Ok(value) = HeaderValue::from_str(&directive) {
                outbound.0.headers.insert(CACHE_CONTROL, value);
            }
        }
        if !policy.enable_etag || outbound.0.status != StatusCode::OK {
            continue;
        }
        let etag = match outbound
            .0
            .headers
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
        {
            Some(existing) => existing,
            None => {
                let computed = ResponseEtag::from(outbound.0.body.as_ref());
                if let Ok(value) = HeaderValue::from_str(&computed.0) {
                    outbound.0.headers.insert(ETAG, value);
                }
                computed.0
            }
        };
        if matches!(call.method, Method::GET | Method::HEAD)
            && let Some(if_none_match) = call
                .headers
                .get(IF_NONE_MATCH)
                .and_then(|v| v.to_str().ok())
            && bool::from(EtagMatches(if_none_match, &etag))
        {
            outbound.0.status = StatusCode::NOT_MODIFIED;
            outbound.0.body = Bytes::new();
            outbound.0.headers.remove(CONTENT_LENGTH);
            outbound.0.headers.remove(CONTENT_TYPE);
        }
    }
}

fn flush_outbound(
    mut responses: Populated<(Entity, &mut OutboundResponse, &mut HttpResponder)>,
    mut commands: Commands,
) {
    for (entity, mut outbound, mut responder) in &mut responses {
        if let Some(tx) = responder.tx.take() {
            let response = mem::replace(&mut outbound.0, HttpResponse::new(StatusCode::OK));
            let _ = tx.send(response);
        }
        commands.entity(entity).remove::<OutboundResponse>();
    }
}
