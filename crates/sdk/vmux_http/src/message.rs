use std::net::SocketAddr;
use std::ops::Deref;

use bevy_ecs::prelude::*;
use bytes::Bytes;
use http::header;
use http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use http_body_util::Full;
use tokio::sync::oneshot;

#[derive(Clone, Debug)]
pub struct Request {
    pub method: Method,
    pub uri: Uri,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    pub remote_addr: Option<SocketAddr>,
}

#[derive(Component, Clone, Debug)]
pub struct Call(pub Request);

impl Deref for Call {
    type Target = Request;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Clone, Debug)]
pub struct Response {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

#[derive(Component, Clone, Debug)]
pub struct OutboundResponse(pub Response);

impl From<StatusCode> for Response {
    fn from(status: StatusCode) -> Self {
        Self {
            status,
            headers: HeaderMap::new(),
            body: Bytes::new(),
        }
    }
}

impl From<(StatusCode, String)> for Response {
    fn from((status, text): (StatusCode, String)) -> Self {
        Self::from((status, "text/plain; charset=utf-8", Bytes::from(text)))
    }
}

impl From<(StatusCode, &str)> for Response {
    fn from((status, text): (StatusCode, &str)) -> Self {
        Self::from((status, text.to_string()))
    }
}

impl From<(StatusCode, &'static str, Bytes)> for Response {
    fn from((status, content_type, body): (StatusCode, &'static str, Bytes)) -> Self {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
        Self {
            status,
            headers,
            body,
        }
    }
}

impl From<(StatusCode, &'static str, String)> for Response {
    fn from((status, content_type, body): (StatusCode, &'static str, String)) -> Self {
        Self::from((status, content_type, Bytes::from(body)))
    }
}

impl From<(StatusCode, &'static str, Vec<u8>)> for Response {
    fn from((status, content_type, body): (StatusCode, &'static str, Vec<u8>)) -> Self {
        Self::from((status, content_type, Bytes::from(body)))
    }
}

impl From<Response> for hyper::Response<Full<Bytes>> {
    fn from(value: Response) -> Self {
        let mut response = Self::new(Full::new(value.body));
        *response.status_mut() = value.status;
        *response.headers_mut() = value.headers;
        response
    }
}

#[derive(Component)]
pub struct Responder {
    pub tx: Option<oneshot::Sender<Response>>,
}

pub struct ReplyChannel {
    pub responder: Responder,
    pub receiver: oneshot::Receiver<Response>,
}

impl Default for ReplyChannel {
    fn default() -> Self {
        let (tx, receiver) = oneshot::channel();
        Self {
            responder: Responder { tx: Some(tx) },
            receiver,
        }
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Response::from((
                StatusCode::INTERNAL_SERVER_ERROR,
                "unhandled request",
            )));
        }
    }
}
