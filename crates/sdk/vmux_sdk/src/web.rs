use std::net::SocketAddr;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, Name, Query, Single,
    With, Without,
};
use bevy_ecs::schedule::ApplyDeferred;
#[cfg(feature = "web")]
use dioxus::prelude::Element;
use vmux_http::{
    AsyncRuntimePlugin, Call, HeaderName, HeaderValue, HttpServerPlugin, HttpServerSet, Method,
    Responder, Response, Server, StatusCode, WebSessionConfig, WebSessionPlugin, WebSessionSet,
};

#[cfg(all(test, feature = "web"))]
mod tests;

const DEFAULT_MAX_EVENT_BYTES: usize = 256 * 1024;
const DEFAULT_PAGE_URL: &str = "http://127.0.0.1/";

#[derive(Clone, Debug, Default)]
pub struct WebPlugin {
    config: Option<WebConfig>,
}

impl WebPlugin {
    pub fn new(config: WebConfig) -> Self {
        Self {
            config: Some(config),
        }
    }

    pub fn bind(addr: SocketAddr) -> Self {
        Self {
            config: Some(WebConfig {
                addr,
                ..WebConfig::default()
            }),
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.config.get_or_insert_with(WebConfig::default).title = title.into();
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.config
            .get_or_insert_with(WebConfig::default)
            .stylesheet = Some(css.into());
        self
    }

    pub fn page_url(mut self, url: &'static str) -> Self {
        self.config.get_or_insert_with(WebConfig::default).page_url = url;
        self
    }

    pub fn permissions(mut self, permissions: &'static [&'static str]) -> Self {
        self.config
            .get_or_insert_with(WebConfig::default)
            .permissions = permissions;
        self
    }

    pub fn token(mut self, token: impl Into<String>) -> Self {
        self.config.get_or_insert_with(WebConfig::default).token = Some(token.into());
        self
    }

    pub fn allowed_origin(mut self, origin: impl Into<String>) -> Self {
        self.config
            .get_or_insert_with(WebConfig::default)
            .allowed_origins
            .push(origin.into());
        self
    }

    pub fn allow_remote(mut self, allow: bool) -> Self {
        self.config
            .get_or_insert_with(WebConfig::default)
            .allow_remote = allow;
        self
    }

    pub fn max_event_bytes(mut self, max_event_bytes: usize) -> Self {
        self.config
            .get_or_insert_with(WebConfig::default)
            .max_event_bytes = max_event_bytes;
        self
    }
}

impl Plugin for WebPlugin {
    fn build(&self, app: &mut App) {
        let config = self.config.clone().unwrap_or_default();
        let existing = app
            .world_mut()
            .query_filtered::<Entity, With<WebConfig>>()
            .iter(app.world())
            .next();
        if let Some(entity) = existing {
            app.world_mut().entity_mut(entity).insert(config);
        } else {
            app.world_mut().spawn((Name::new("Web config"), config));
        }
        app.add_plugins(WebSessionPlugin)
            .configure_sets(
                Update,
                (WebSet::Dispatch, WebSet::Route, WebSet::Fallback)
                    .chain()
                    .in_set(HttpServerSet::Serve)
                    .after(WebSessionSet::Serve),
            )
            .add_systems(
                Update,
                (
                    (dispatch, ApplyDeferred).chain().in_set(WebSet::Dispatch),
                    fallback.in_set(WebSet::Fallback),
                ),
            );
        if self.config.is_some() {
            app.add_systems(Startup, bind_server);
        }
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<AsyncRuntimePlugin>(),
            "WebPlugin requires AsyncRuntimePlugin"
        );
        assert!(
            app.is_plugin_added::<HttpServerPlugin>(),
            "WebPlugin requires HttpServerPlugin"
        );
    }
}

#[vmux_ecs::system_set]
pub enum WebSet {
    Dispatch,
    Route,
    Fallback,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WebServer;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WebConfig {
    pub addr: SocketAddr,
    pub title: String,
    pub stylesheet: Option<String>,
    pub page_url: &'static str,
    pub permissions: &'static [&'static str],
    pub token: Option<String>,
    pub allowed_origins: Vec<String>,
    pub allow_remote: bool,
    pub max_event_bytes: usize,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            addr: SocketAddr::from(([127, 0, 0, 1], 3030)),
            title: String::from("Vmux Web App"),
            stylesheet: None,
            page_url: DEFAULT_PAGE_URL,
            permissions: &[],
            token: None,
            allowed_origins: Vec::new(),
            allow_remote: false,
            max_event_bytes: DEFAULT_MAX_EVENT_BYTES,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebDocument {
    pub title: String,
    pub stylesheet: Option<String>,
    pub body: String,
    pub status: StatusCode,
}

impl Default for WebDocument {
    fn default() -> Self {
        Self {
            title: String::new(),
            stylesheet: None,
            body: String::new(),
            status: StatusCode::OK,
        }
    }
}

impl From<(&WebConfig, String)> for WebDocument {
    fn from((config, body): (&WebConfig, String)) -> Self {
        Self {
            title: config.title.clone(),
            stylesheet: config.stylesheet.clone(),
            body,
            status: StatusCode::OK,
        }
    }
}

impl From<(&WebConfig, &str)> for WebDocument {
    fn from((config, body): (&WebConfig, &str)) -> Self {
        Self::from((config, body.to_string()))
    }
}

#[cfg(feature = "web")]
impl From<(&WebConfig, Element)> for WebDocument {
    fn from((config, element): (&WebConfig, Element)) -> Self {
        Self::from((config, dioxus_ssr::render_element(element)))
    }
}

#[cfg(feature = "web")]
impl From<(&WebConfig, StatusCode, Element)> for WebDocument {
    fn from((config, status, element): (&WebConfig, StatusCode, Element)) -> Self {
        let mut document = Self::from((config, element));
        document.status = status;
        document
    }
}

impl From<WebDocument> for String {
    fn from(document: WebDocument) -> Self {
        let escaped_title = document
            .title
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        match document.stylesheet.as_deref().filter(|css| !css.is_empty()) {
            Some(css) => {
                let safe_css = css.replace("</", "<\\/");
                format!(
                    "<!doctype html><html><head><meta charset=\"utf-8\"><title>{escaped_title}</title><style>{safe_css}</style></head><body>{}</body></html>",
                    document.body
                )
            }
            None => format!(
                "<!doctype html><html><head><meta charset=\"utf-8\"><title>{escaped_title}</title></head><body>{}</body></html>",
                document.body
            ),
        }
    }
}

impl From<WebDocument> for Response {
    fn from(document: WebDocument) -> Self {
        let status = document.status;
        let mut response = Self::from((status, "text/html; charset=utf-8", String::from(document)));
        response.headers.insert(
            HeaderName::from_static("x-content-type-options"),
            HeaderValue::from_static("nosniff"),
        );
        response.headers.insert(
            HeaderName::from_static("x-frame-options"),
            HeaderValue::from_static("DENY"),
        );
        response
    }
}

#[derive(EntityEvent, Clone, Debug)]
pub struct WebRequest {
    #[event_target]
    pub entity: Entity,
    pub method: Method,
    pub path: String,
    pub query: Option<String>,
}

#[derive(Component)]
struct Dispatched;

fn bind_server(config: Single<&WebConfig>, mut commands: Commands) {
    commands.spawn((
        Name::new(config.title.clone()),
        Server::from(config.addr),
        WebServer,
        WebSessionConfig {
            title: config.title.clone(),
            page_url: config.page_url,
            permissions: config.permissions,
            token: config.token.clone(),
            allowed_origins: config.allowed_origins.clone(),
            allow_remote: config.allow_remote,
            max_event_bytes: config.max_event_bytes,
        },
    ));
}

fn dispatch(
    servers: Query<(), With<WebServer>>,
    requests: Query<(Entity, &ChildOf, &Call, &Responder), Without<Dispatched>>,
    mut commands: Commands,
) {
    for (entity, child_of, request, responder) in &requests {
        if !servers.contains(child_of.parent())
            || responder.tx.is_none()
            || request.uri.path().starts_with("/__vmux/ui/")
        {
            continue;
        }
        commands.entity(entity).insert(Dispatched);
        commands.trigger(WebRequest {
            entity,
            method: request.method.clone(),
            path: request.uri.path().to_string(),
            query: request.uri.query().map(str::to_string),
        });
    }
}

fn fallback(
    servers: Query<(), With<WebServer>>,
    mut requests: Query<(&ChildOf, &mut Responder), With<Dispatched>>,
) {
    for (child_of, mut responder) in &mut requests {
        if servers.contains(child_of.parent())
            && let Some(tx) = responder.tx.take()
        {
            let _ = tx.send(Response::from((StatusCode::NOT_FOUND, "not found")));
        }
    }
}
