use std::net::SocketAddr;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, Name, Query, Single,
    With, Without,
};
use bevy_ecs::schedule::ApplyDeferred;
use bevy_ecs::system::SystemParam;
#[cfg(feature = "web")]
use dioxus::prelude::Element;
use serde::Serialize;
use vmux_http::{
    HeaderName, HttpCall, HttpRequest, HttpResponder, HttpResponse, HttpServer, HttpServerPlugin,
    HttpServerSet, Method, StatusCode, TokioRuntimePlugin,
};
#[cfg(feature = "ui-bridge")]
use vmux_http::{WebSessionConfig, WebSessionPlugin, WebSessionSet};

#[cfg(all(test, feature = "web"))]
mod tests;

#[cfg(feature = "ui-bridge")]
const DEFAULT_MAX_EVENT_BYTES: usize = 256 * 1024;
#[cfg(feature = "ui-bridge")]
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

    #[cfg(feature = "ui-bridge")]
    pub fn page_url(mut self, url: &'static str) -> Self {
        self.config.get_or_insert_with(WebConfig::default).page_url = url;
        self
    }

    #[cfg(feature = "ui-bridge")]
    pub fn permissions(mut self, permissions: &'static [&'static str]) -> Self {
        self.config
            .get_or_insert_with(WebConfig::default)
            .permissions = permissions;
        self
    }

    #[cfg(feature = "ui-bridge")]
    pub fn token(mut self, token: impl Into<String>) -> Self {
        self.config.get_or_insert_with(WebConfig::default).token = Some(token.into());
        self
    }

    #[cfg(feature = "ui-bridge")]
    pub fn allowed_origin(mut self, origin: impl Into<String>) -> Self {
        self.config
            .get_or_insert_with(WebConfig::default)
            .allowed_origins
            .push(origin.into());
        self
    }

    #[cfg(feature = "ui-bridge")]
    pub fn allow_remote(mut self, allow: bool) -> Self {
        self.config
            .get_or_insert_with(WebConfig::default)
            .allow_remote = allow;
        self
    }

    #[cfg(feature = "ui-bridge")]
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
        #[cfg(feature = "ui-bridge")]
        app.add_plugins(WebSessionPlugin).configure_sets(
            Update,
            (WebSet::Dispatch, WebSet::Route, WebSet::Fallback)
                .chain()
                .in_set(HttpServerSet::Serve)
                .after(WebSessionSet::Serve),
        );
        #[cfg(not(feature = "ui-bridge"))]
        app.configure_sets(
            Update,
            (WebSet::Dispatch, WebSet::Route, WebSet::Fallback)
                .chain()
                .in_set(HttpServerSet::Serve),
        );
        app.add_systems(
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
            app.is_plugin_added::<TokioRuntimePlugin>(),
            "WebPlugin requires TokioRuntimePlugin"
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
    #[cfg(feature = "ui-bridge")]
    pub page_url: &'static str,
    #[cfg(feature = "ui-bridge")]
    pub permissions: &'static [&'static str],
    #[cfg(feature = "ui-bridge")]
    pub token: Option<String>,
    #[cfg(feature = "ui-bridge")]
    pub allowed_origins: Vec<String>,
    #[cfg(feature = "ui-bridge")]
    pub allow_remote: bool,
    #[cfg(feature = "ui-bridge")]
    pub max_event_bytes: usize,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            addr: SocketAddr::from(([127, 0, 0, 1], 3030)),
            title: String::from("Vmux Web App"),
            stylesheet: None,
            #[cfg(feature = "ui-bridge")]
            page_url: DEFAULT_PAGE_URL,
            #[cfg(feature = "ui-bridge")]
            permissions: &[],
            #[cfg(feature = "ui-bridge")]
            token: None,
            #[cfg(feature = "ui-bridge")]
            allowed_origins: Vec::new(),
            #[cfg(feature = "ui-bridge")]
            allow_remote: false,
            #[cfg(feature = "ui-bridge")]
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

impl From<WebDocument> for HttpResponse {
    fn from(document: WebDocument) -> Self {
        let status = document.status;
        HttpResponse::html(status, String::from(document))
            .with_header(HeaderName::from_static("x-content-type-options"), "nosniff")
            .with_header(HeaderName::from_static("x-frame-options"), "DENY")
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

#[derive(SystemParam)]
pub struct WebResponder<'w, 's> {
    config: Single<'w, 's, &'static WebConfig>,
    requests: Query<'w, 's, &'static HttpCall>,
    responders: Query<'w, 's, &'static mut HttpResponder>,
}

impl WebResponder<'_, '_> {
    pub fn request(&self, entity: Entity) -> Option<&HttpRequest> {
        self.requests.get(entity).ok().map(|call| &call.0)
    }

    pub fn is_responded(&self, entity: Entity) -> bool {
        self.responders
            .get(entity)
            .map_or(true, |responder| responder.tx.is_none())
    }

    pub fn respond(&mut self, entity: Entity, response: HttpResponse) -> bool {
        let Ok(mut responder) = self.responders.get_mut(entity) else {
            return false;
        };
        let Some(tx) = responder.tx.take() else {
            return false;
        };
        tx.send(response).is_ok()
    }

    #[cfg(feature = "web")]
    pub fn page(&mut self, entity: Entity, element: Element) -> bool {
        self.page_with_status(entity, StatusCode::OK, element)
    }

    #[cfg(feature = "web")]
    pub fn page_with_status(
        &mut self,
        entity: Entity,
        status: StatusCode,
        element: Element,
    ) -> bool {
        if self.is_responded(entity) {
            return false;
        }
        let body = dioxus_ssr::render_element(element);
        let mut document = WebDocument::from((*self.config, body));
        document.status = status;
        self.respond(entity, HttpResponse::from(document))
    }

    pub fn html(&mut self, entity: Entity, body: impl AsRef<str>) -> bool {
        if self.is_responded(entity) {
            return false;
        }
        let document = WebDocument::from((*self.config, body.as_ref()));
        self.respond(entity, HttpResponse::from(document))
    }

    pub fn document(&mut self, entity: Entity, document: WebDocument) -> bool {
        if self.is_responded(entity) {
            return false;
        }
        self.respond(entity, HttpResponse::from(document))
    }

    pub fn json<T: Serialize>(&mut self, entity: Entity, value: &T) -> bool {
        self.json_with_status(entity, StatusCode::OK, value)
    }

    pub fn json_with_status<T: Serialize>(
        &mut self,
        entity: Entity,
        status: StatusCode,
        value: &T,
    ) -> bool {
        if self.is_responded(entity) {
            return false;
        }
        let response = HttpResponse::json(status, value)
            .unwrap_or_else(|error| HttpResponse::internal_error(error.to_string()));
        self.respond(entity, response)
    }

    pub fn text(&mut self, entity: Entity, text: impl Into<String>) -> bool {
        if self.is_responded(entity) {
            return false;
        }
        self.respond(entity, HttpResponse::text(StatusCode::OK, text))
    }

    pub fn redirect(&mut self, entity: Entity, location: impl AsRef<str>) -> bool {
        if self.is_responded(entity) {
            return false;
        }
        let response = HttpResponse::new(StatusCode::SEE_OTHER)
            .with_header(HeaderName::from_static("location"), location.as_ref());
        self.respond(entity, response)
    }
}

#[derive(Component)]
struct Dispatched;

#[cfg(feature = "ui-bridge")]
fn bind_server(config: Single<&WebConfig>, mut commands: Commands) {
    commands.spawn((
        Name::new(config.title.clone()),
        HttpServer::bind(config.addr),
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

#[cfg(not(feature = "ui-bridge"))]
fn bind_server(config: Single<&WebConfig>, mut commands: Commands) {
    commands.spawn((HttpServer::bind(config.addr), WebServer));
}

fn dispatch(
    servers: Query<(), With<WebServer>>,
    requests: Query<(Entity, &ChildOf, &HttpCall, &HttpResponder), Without<Dispatched>>,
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
    mut requests: Query<(&ChildOf, &mut HttpResponder), With<Dispatched>>,
) {
    for (child_of, mut responder) in &mut requests {
        if servers.contains(child_of.parent())
            && let Some(tx) = responder.tx.take()
        {
            let _ = tx.send(HttpResponse::not_found());
        }
    }
}
