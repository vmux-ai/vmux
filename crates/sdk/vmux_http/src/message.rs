use std::net::SocketAddr;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bytes::Bytes;
pub use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use http_body_util::Full;
use serde::Serialize;
use tokio::sync::oneshot;

#[derive(Component, Clone, Debug)]
pub struct HttpRequest {
    pub method: Method,
    pub uri: Uri,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    pub remote_addr: Option<SocketAddr>,
}

#[derive(Clone, Debug)]
pub struct HttpResponse {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
}

impl HttpResponse {
    pub fn new(status: StatusCode) -> Self {
        Self {
            status,
            headers: HeaderMap::new(),
            body: Bytes::new(),
        }
    }

    pub fn ok(body: impl Into<Bytes>) -> Self {
        Self::new(StatusCode::OK).with_body(body)
    }

    pub fn text(status: StatusCode, text: impl Into<String>) -> Self {
        Self::new(status)
            .with_header(
                http::header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )
            .with_body(Bytes::from(text.into()))
    }

    pub fn html(status: StatusCode, body: impl Into<String>) -> Self {
        Self::new(status)
            .with_header(
                http::header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            )
            .with_body(Bytes::from(body.into()))
    }

    pub fn json<T: Serialize>(status: StatusCode, value: &T) -> Result<Self, serde_json::Error> {
        let body = serde_json::to_vec(value)?;
        Ok(Self::new(status)
            .with_header(
                http::header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )
            .with_body(body))
    }

    pub fn not_found() -> Self {
        Self::text(StatusCode::NOT_FOUND, "not found")
    }

    pub fn internal_error(message: impl Into<String>) -> Self {
        Self::text(StatusCode::INTERNAL_SERVER_ERROR, message)
    }

    pub fn with_header<K, V>(mut self, name: K, value: V) -> Self
    where
        K: TryInto<HeaderName>,
        V: TryInto<HeaderValue>,
    {
        match (name.try_into(), value.try_into()) {
            (Ok(name), Ok(value)) => {
                self.headers.insert(name, value);
            }
            _ => {
                tracing::warn!("ignoring invalid HTTP response header");
            }
        }
        self
    }

    pub fn with_body(mut self, body: impl Into<Bytes>) -> Self {
        self.body = body.into();
        self
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }
}

impl From<HttpResponse> for hyper::Response<Full<Bytes>> {
    fn from(value: HttpResponse) -> Self {
        let mut response = Self::new(Full::new(value.body));
        *response.status_mut() = value.status;
        *response.headers_mut() = value.headers;
        response
    }
}

#[derive(Component)]
pub struct HttpResponder {
    pub tx: Option<oneshot::Sender<HttpResponse>>,
}

impl HttpResponder {
    pub(crate) fn new(tx: oneshot::Sender<HttpResponse>) -> Self {
        Self { tx: Some(tx) }
    }
}

#[derive(SystemParam)]
pub struct HttpReply<'w, 's> {
    responders: Query<'w, 's, &'static mut HttpResponder>,
}

impl HttpReply<'_, '_> {
    pub fn channel() -> (HttpResponder, oneshot::Receiver<HttpResponse>) {
        let (tx, rx) = oneshot::channel();
        (HttpResponder::new(tx), rx)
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

    pub fn is_responded(&self, entity: Entity) -> bool {
        self.responders
            .get(entity)
            .map_or(true, |responder| responder.tx.is_none())
    }
}

impl Drop for HttpResponder {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(HttpResponse::internal_error("unhandled request"));
        }
    }
}
