use std::net::SocketAddr;

use crate::{
    HeaderName, HttpRequest, HttpResponder, HttpResponse, HttpServer, HttpServerPlugin,
    HttpServerSet, Method, StatusCode, TokioRuntimePlugin,
};
use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, Query, Res, Resource,
    With, Without,
};
use bevy_ecs::schedule::ApplyDeferred;
use bevy_ecs::system::SystemParam;
use dioxus::prelude::Element;
use serde::Serialize;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct WebPagePlugin {
    config: WebServerConfig,
}

impl WebPagePlugin {
    pub fn new(config: WebServerConfig) -> Self {
        Self { config }
    }

    pub fn bind(addr: SocketAddr) -> Self {
        Self {
            config: WebServerConfig::bind(addr),
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.config = self.config.title(title);
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.config = self.config.stylesheet(css);
        self
    }
}

impl Plugin for WebPagePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TokioRuntimePlugin>() {
            app.add_plugins(TokioRuntimePlugin::default());
        }
        if !app.is_plugin_added::<HttpServerPlugin>() {
            app.add_plugins(HttpServerPlugin);
        }
        app.insert_resource(self.config.clone())
            .configure_sets(
                Update,
                (
                    WebPageSet::Dispatch,
                    WebPageSet::Route,
                    WebPageSet::Fallback,
                )
                    .chain()
                    .in_set(HttpServerSet::Serve),
            )
            .add_systems(Startup, bind_server)
            .add_systems(
                Update,
                (
                    (dispatch, ApplyDeferred)
                        .chain()
                        .in_set(WebPageSet::Dispatch),
                    fallback.in_set(WebPageSet::Fallback),
                ),
            );
    }
}

#[vmux_ecs::system_set]
pub enum WebPageSet {
    Dispatch,
    Route,
    Fallback,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WebServer;

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct WebServerConfig {
    pub addr: SocketAddr,
    pub title: String,
    pub stylesheet: Option<String>,
}

impl Default for WebServerConfig {
    fn default() -> Self {
        Self {
            addr: SocketAddr::from(([127, 0, 0, 1], 3030)),
            title: String::from("Vmux Web App"),
            stylesheet: None,
        }
    }
}

impl WebServerConfig {
    pub fn bind(addr: SocketAddr) -> Self {
        Self {
            addr,
            ..Default::default()
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.stylesheet = Some(css.into());
        self
    }

    pub fn document(&self, body: impl Into<String>) -> WebDocument {
        WebDocument {
            title: self.title.clone(),
            stylesheet: self.stylesheet.clone(),
            body: body.into(),
            status: StatusCode::OK,
        }
    }

    pub fn render_element(&self, element: Element) -> HttpResponse {
        WebDocument::render(&self.title, self.stylesheet.as_deref(), element)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebDocument {
    pub title: String,
    pub stylesheet: Option<String>,
    pub body: String,
    pub status: StatusCode,
}

impl WebDocument {
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            stylesheet: None,
            body: body.into(),
            status: StatusCode::OK,
        }
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.stylesheet = Some(css.into());
        self
    }

    pub fn status(mut self, status: StatusCode) -> Self {
        self.status = status;
        self
    }

    pub fn html(title: &str, stylesheet: Option<&str>, body: &str) -> HttpResponse {
        Self::with_security_headers(HttpResponse::html(
            StatusCode::OK,
            Self::format_html(title, stylesheet, body),
        ))
    }

    pub fn render(title: &str, stylesheet: Option<&str>, element: Element) -> HttpResponse {
        let body = dioxus_ssr::render_element(element);
        Self::html(title, stylesheet, &body)
    }

    pub fn into_html(self) -> String {
        Self::format_html(&self.title, self.stylesheet.as_deref(), &self.body)
    }

    pub fn into_response(self) -> HttpResponse {
        let status = self.status;
        Self::with_security_headers(HttpResponse::html(status, self.into_html()))
    }

    fn with_security_headers(response: HttpResponse) -> HttpResponse {
        response
            .with_header(HeaderName::from_static("x-content-type-options"), "nosniff")
            .with_header(HeaderName::from_static("x-frame-options"), "DENY")
    }

    fn format_html(title: &str, stylesheet: Option<&str>, body: &str) -> String {
        let escaped_title = title
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        match stylesheet.filter(|css| !css.is_empty()) {
            Some(css) => {
                let safe_css = css.replace("</", "<\\/");
                format!(
                    "<!doctype html><html><head><meta charset=\"utf-8\"><title>{escaped_title}</title><style>{safe_css}</style></head><body>{body}</body></html>"
                )
            }
            None => format!(
                "<!doctype html><html><head><meta charset=\"utf-8\"><title>{escaped_title}</title></head><body>{body}</body></html>"
            ),
        }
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

impl WebRequest {
    pub fn method(&self) -> &Method {
        &self.method
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }

    pub fn is_get(&self, path: &str) -> bool {
        self.method == Method::GET && self.path == path
    }

    pub fn is_post(&self, path: &str) -> bool {
        self.method == Method::POST && self.path == path
    }

    pub fn is_route(&self, method: Method, path: &str) -> bool {
        self.method == method && self.path == path
    }
}

#[derive(SystemParam)]
pub struct WebResponder<'w, 's> {
    config: Res<'w, WebServerConfig>,
    requests: Query<'w, 's, (&'static HttpRequest, &'static mut HttpResponder)>,
}

impl WebResponder<'_, '_> {
    pub fn config(&self) -> &WebServerConfig {
        &self.config
    }

    pub fn request(&self, entity: Entity) -> Option<&HttpRequest> {
        self.requests.get(entity).ok().map(|(request, _)| request)
    }

    pub fn is_responded(&self, entity: Entity) -> bool {
        self.requests
            .get(entity)
            .map_or(true, |(_, responder)| responder.tx.is_none())
    }

    pub fn respond(&mut self, entity: Entity, response: HttpResponse) -> bool {
        let Ok((_, mut responder)) = self.requests.get_mut(entity) else {
            return false;
        };
        if responder.tx.is_none() {
            return false;
        }
        crate::HttpReply(&mut responder).respond(response)
    }

    pub fn page(&mut self, entity: Entity, element: Element) -> bool {
        self.page_with_status(entity, StatusCode::OK, element)
    }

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
        let document = self.config.document(body).status(status);
        self.respond(entity, document.into_response())
    }

    pub fn html(&mut self, entity: Entity, body: impl AsRef<str>) -> bool {
        if self.is_responded(entity) {
            return false;
        }
        let document = self.config.document(body.as_ref());
        self.respond(entity, document.into_response())
    }

    pub fn document(&mut self, entity: Entity, document: WebDocument) -> bool {
        if self.is_responded(entity) {
            return false;
        }
        self.respond(entity, document.into_response())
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

fn bind_server(config: Res<WebServerConfig>, mut commands: Commands) {
    commands.spawn((HttpServer::bind(config.addr), WebServer));
}

type PendingRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static HttpRequest,
        &'static HttpResponder,
    ),
    Without<Dispatched>,
>;

fn dispatch(
    servers: Query<(), With<WebServer>>,
    requests: PendingRequests,
    mut commands: Commands,
) {
    for (entity, child_of, request, responder) in &requests {
        if !servers.contains(child_of.parent()) || responder.tx.is_none() {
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
        if servers.contains(child_of.parent()) && responder.tx.is_some() {
            crate::HttpReply(&mut responder).respond(HttpResponse::not_found());
        }
    }
}
