use std::cell::Cell;
use std::rc::Rc;
use std::task::Waker;

pub use crate::LifecycleUpdate;
use vmux_ui::hooks::EventListenerError;
use wry::http::{Response, header::CONTENT_TYPE};

pub struct Embedding {
    pub outbox: Outbox,
    pub assets: Assets,
    pub waker: Waker,
    pub lifecycle: LifecycleSink,
    pub navigation_revision: Rc<Cell<u64>>,
    pub ipc_epoch: Rc<Cell<u64>>,
}

#[derive(Clone)]
pub struct LifecycleSink(pub Rc<dyn Fn(LifecycleUpdate)>);

impl Default for LifecycleSink {
    fn default() -> Self {
        Self(Rc::new(|_| {}))
    }
}

#[derive(Clone)]
pub struct Assets(pub Rc<dyn Fn(&str, AssetReply)>);

#[derive(Clone)]
pub struct Outbox {
    pub send: Rc<dyn Fn(&str, &[u8], u64, u64) -> Result<(), EventListenerError>>,
    pub on_page: Option<Rc<dyn Fn(&str)>>,
    pub on_title: Option<Rc<dyn Fn(&str)>>,
    pub on_favicon: Option<Rc<dyn Fn(&str)>>,
    pub on_console: Option<Rc<dyn Fn(&str, &str)>>,
}

pub struct AssetReply(wry::RequestAsyncResponder);

impl From<wry::RequestAsyncResponder> for AssetReply {
    fn from(responder: wry::RequestAsyncResponder) -> Self {
        Self(responder)
    }
}

#[derive(Clone, Copy)]
pub struct AssetResponse;

impl From<(AssetReply, &str)> for AssetResponse {
    fn from((reply, reason): (AssetReply, &str)) -> Self {
        let response = Response::builder()
            .status(500)
            .header(CONTENT_TYPE, "text/plain")
            .body(reason.as_bytes().to_vec())
            .expect("a literal status and body always build");
        reply.0.respond(response);
        Self
    }
}

impl From<(AssetReply, u16, &str, Vec<u8>)> for AssetResponse {
    fn from((reply, status, mime, body): (AssetReply, u16, &str, Vec<u8>)) -> Self {
        let built = Response::builder()
            .status(status)
            .header(CONTENT_TYPE, mime)
            .header("x-content-type-options", "nosniff")
            .body(body);
        match built {
            Ok(response) => {
                reply.0.respond(response);
                Self
            }
            Err(error) => {
                tracing::error!("vmux_page: an asset response would not build: {error}");
                Self::from((reply, "response invalid"))
            }
        }
    }
}
