use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bytes::Bytes;
use http::header::{CONTENT_LENGTH, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use vmux_ecs::time::{Clock, Instant};

use crate::{HttpCall, HttpRequest, HttpResponder, HttpResponse, HttpServerSet, MiddlewareSet};

const X_CACHE: HeaderName = HeaderName::from_static("x-cache");

pub struct ResponseCachePlugin;

impl Plugin for ResponseCachePlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<ResponseCacheInstalled>() {
            return;
        }
        app.init_resource::<ResponseCacheInstalled>()
            .init_resource::<Clock>()
            .add_message::<CacheStoreResponse>()
            .add_message::<InvalidateCacheTag>()
            .add_message::<CacheRevalidationRequested>()
            .configure_sets(
                Update,
                (ResponseCacheSet::Maintain, ResponseCacheSet::Lookup)
                    .chain()
                    .after(MiddlewareSet::Ingress)
                    .before(HttpServerSet::Serve),
            )
            .add_systems(
                Update,
                (store_entries, invalidate_tags, advance_ttls)
                    .chain()
                    .in_set(ResponseCacheSet::Maintain),
            )
            .add_systems(Update, serve_entries.in_set(ResponseCacheSet::Lookup));
    }
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ResponseCacheInstalled;

#[vmux_ecs::system_set]
pub enum ResponseCacheSet {
    Maintain,
    Lookup,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResponseCacheKey {
    pub method: Method,
    pub path: String,
    pub query: Option<String>,
    pub vary: Option<String>,
}

impl From<&HttpRequest> for ResponseCacheKey {
    fn from(request: &HttpRequest) -> Self {
        let method = if request.method == Method::HEAD {
            Method::GET
        } else {
            request.method.clone()
        };
        Self {
            method,
            path: request.uri.path().to_string(),
            query: request.uri.query().map(str::to_string),
            vary: None,
        }
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CacheTags(pub Vec<String>);

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResponseEtag(pub String);

impl From<&[u8]> for ResponseEtag {
    fn from(bytes: &[u8]) -> Self {
        let mut h1: u64 = 0xcbf29ce484222325;
        let mut h2: u64 = 0x84222325cbf29ce4;
        for (idx, &byte) in bytes.iter().enumerate() {
            h1 ^= u64::from(byte);
            h1 = h1.wrapping_mul(0x100000001b3);
            h2 ^= u64::from(byte).wrapping_add(idx as u64);
            h2 = h2.wrapping_mul(0x9e3779b97f4a7c15);
            h2 = h2.rotate_left(13);
        }
        Self(format!("\"{h1:016x}{h2:016x}\""))
    }
}

#[derive(Component, Clone, Debug)]
pub struct CachedResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl From<&HttpResponse> for CachedResponse {
    fn from(response: &HttpResponse) -> Self {
        Self {
            status: response.status,
            headers: response.headers.clone(),
            body: response.body.clone(),
        }
    }
}

impl From<&CachedResponse> for HttpResponse {
    fn from(cached: &CachedResponse) -> Self {
        Self {
            status: cached.status,
            headers: cached.headers.clone(),
            body: cached.body.clone(),
        }
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CacheEntryState {
    #[default]
    Fresh,
    Stale,
    Revalidating,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheTtl {
    pub stored_at: Instant,
    pub max_age: Duration,
    pub stale_while_revalidate: Duration,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CacheInvalidationMode {
    #[default]
    Stale,
    Purge,
}

#[derive(Message, Clone, Debug)]
pub struct CacheStoreResponse {
    pub key: ResponseCacheKey,
    pub tags: Vec<String>,
    pub response: HttpResponse,
    pub etag: Option<ResponseEtag>,
    pub max_age: Duration,
    pub stale_while_revalidate: Duration,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct InvalidateCacheTag {
    pub tag: String,
    pub mode: CacheInvalidationMode,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CacheRevalidationRequested {
    pub entity: Entity,
    pub key: ResponseCacheKey,
    pub tags: Vec<String>,
}

#[derive(Clone, Copy)]
pub(crate) struct EtagMatches<'a>(pub(crate) &'a str, pub(crate) &'a str);

impl From<EtagMatches<'_>> for bool {
    fn from(EtagMatches(if_none_match, etag): EtagMatches<'_>) -> Self {
        let target = etag.trim().strip_prefix("W/").unwrap_or(etag.trim());
        for candidate in if_none_match.split(',') {
            let trimmed = candidate.trim();
            if trimmed == "*" {
                return true;
            }
            let normalized = trimmed.strip_prefix("W/").unwrap_or(trimmed);
            if !normalized.is_empty() && normalized == target {
                return true;
            }
        }
        false
    }
}

fn store_entries(
    clock: Res<Clock>,
    mut incoming: MessageReader<CacheStoreResponse>,
    mut entries: Query<(
        &ResponseCacheKey,
        &mut CacheTags,
        &mut ResponseEtag,
        &mut CachedResponse,
        &mut CacheEntryState,
        &mut CacheTtl,
    )>,
    mut commands: Commands,
) {
    let now = clock.now();
    let mut pending: Vec<(
        ResponseCacheKey,
        CacheTags,
        ResponseEtag,
        CachedResponse,
        CacheTtl,
    )> = Vec::new();
    for msg in incoming.read() {
        let etag = msg
            .etag
            .clone()
            .unwrap_or_else(|| ResponseEtag::from(msg.response.body()));
        let cached = CachedResponse::from(&msg.response);
        let ttl = CacheTtl {
            stored_at: now,
            max_age: msg.max_age,
            stale_while_revalidate: msg.stale_while_revalidate,
        };
        if let Some((_, mut tags, mut cur_etag, mut cur_resp, mut state, mut cur_ttl)) =
            entries.iter_mut().find(|(k, ..)| **k == msg.key)
        {
            tags.0 = msg.tags.clone();
            *cur_etag = etag;
            *cur_resp = cached;
            *state = CacheEntryState::Fresh;
            *cur_ttl = ttl;
        } else if let Some(slot) = pending.iter_mut().find(|(k, ..)| *k == msg.key) {
            slot.1 = CacheTags(msg.tags.clone());
            slot.2 = etag;
            slot.3 = cached;
            slot.4 = ttl;
        } else {
            pending.push((
                msg.key.clone(),
                CacheTags(msg.tags.clone()),
                etag,
                cached,
                ttl,
            ));
        }
    }
    for (key, tags, etag, cached, ttl) in pending {
        commands.spawn((key, tags, etag, cached, CacheEntryState::Fresh, ttl));
    }
}

fn invalidate_tags(
    mut requests: MessageReader<InvalidateCacheTag>,
    mut entries: Query<(Entity, &CacheTags, &mut CacheEntryState)>,
    mut commands: Commands,
) {
    for msg in requests.read() {
        for (entity, tags, mut state) in &mut entries {
            if !tags.0.iter().any(|tag| tag == &msg.tag) {
                continue;
            }
            match msg.mode {
                CacheInvalidationMode::Stale => {
                    if *state == CacheEntryState::Fresh {
                        *state = CacheEntryState::Stale;
                    }
                }
                CacheInvalidationMode::Purge => {
                    commands.entity(entity).try_despawn();
                }
            }
        }
    }
}

fn advance_ttls(
    clock: Res<Clock>,
    mut entries: Populated<(Entity, &CacheTtl, &mut CacheEntryState)>,
    mut commands: Commands,
) {
    let now = clock.now();
    for (entity, ttl, mut state) in &mut entries {
        let elapsed = now.saturating_duration_since(ttl.stored_at);
        let total = ttl.max_age.saturating_add(ttl.stale_while_revalidate);
        if elapsed >= total && !total.is_zero() {
            commands.entity(entity).try_despawn();
        } else if *state == CacheEntryState::Fresh && elapsed >= ttl.max_age {
            *state = CacheEntryState::Stale;
        }
    }
}

fn serve_entries(
    clock: Res<Clock>,
    mut entries: Query<(
        Entity,
        &ResponseCacheKey,
        &CacheTags,
        &ResponseEtag,
        &CachedResponse,
        &mut CacheEntryState,
        &CacheTtl,
    )>,
    mut requests: Populated<(&HttpCall, &mut HttpResponder)>,
    mut revalidations: MessageWriter<CacheRevalidationRequested>,
) {
    let now = clock.now();
    for (call, mut responder) in &mut requests {
        if responder.tx.is_none() || !matches!(call.method, Method::GET | Method::HEAD) {
            continue;
        }
        let lookup_key = ResponseCacheKey::from(&call.0);
        let Some((entity, key, tags, etag, cached, mut state, ttl)) =
            entries.iter_mut().find(|(_, k, ..)| **k == lookup_key)
        else {
            continue;
        };
        let elapsed = now.saturating_duration_since(ttl.stored_at);
        let total = ttl.max_age.saturating_add(ttl.stale_while_revalidate);
        if elapsed >= total && !total.is_zero() {
            continue;
        }
        let cache_label = match *state {
            CacheEntryState::Fresh => HeaderValue::from_static("HIT"),
            CacheEntryState::Stale => {
                *state = CacheEntryState::Revalidating;
                revalidations.write(CacheRevalidationRequested {
                    entity,
                    key: key.clone(),
                    tags: tags.0.clone(),
                });
                HeaderValue::from_static("STALE")
            }
            CacheEntryState::Revalidating => HeaderValue::from_static("REVALIDATING"),
        };
        let mut response = HttpResponse::from(cached);
        if let Ok(etag_val) = HeaderValue::from_str(&etag.0) {
            response.headers.insert(ETAG, etag_val);
        }
        response.headers.insert(X_CACHE, cache_label);
        if let Some(if_none_match) = call
            .headers
            .get(IF_NONE_MATCH)
            .and_then(|v| v.to_str().ok())
            && bool::from(EtagMatches(if_none_match, &etag.0))
        {
            response.status = StatusCode::NOT_MODIFIED;
            response.body = Bytes::new();
            response.headers.remove(CONTENT_LENGTH);
            response.headers.remove(CONTENT_TYPE);
        } else if call.method == Method::HEAD {
            response.body = Bytes::new();
        }
        if let Some(tx) = responder.tx.take() {
            let _ = tx.send(response);
        }
    }
}
