use std::cell::Cell;
use std::rc::Rc;
use std::task::Waker;

pub use crate::LifecycleUpdate;
use vmux_ui::hooks::EventListenerError;

pub struct Embedding {
    pub outbox: Outbox,
    pub assets: Assets,
    pub waker: Waker,
    pub lifecycle: LifecycleSink,
    pub navigation_revision: Rc<Cell<u64>>,
    pub ipc_epoch: Rc<Cell<u64>>,
}

#[derive(Clone)]
pub struct LifecycleSink(Rc<dyn Fn(LifecycleUpdate)>);

impl Default for LifecycleSink {
    fn default() -> Self {
        Self(Rc::new(|_| {}))
    }
}

impl LifecycleSink {
    pub fn new(handler: impl Fn(LifecycleUpdate) + 'static) -> Self {
        Self(Rc::new(handler))
    }

    pub fn update(&self, update: LifecycleUpdate) {
        (self.0)(update);
    }
}

#[derive(Clone)]
pub struct Assets(Rc<dyn Fn(&str, AssetReply)>);

impl Assets {
    pub fn new(handler: impl Fn(&str, AssetReply) + 'static) -> Self {
        Self(Rc::new(handler))
    }

    pub fn fetch(&self, url: &str, reply: AssetReply) {
        (self.0)(url, reply);
    }
}

#[derive(Clone)]
pub struct Outbox {
    send: Rc<dyn Fn(&str, &[u8], u64, u64) -> Result<(), EventListenerError>>,
    on_page: Option<Rc<dyn Fn(&str)>>,
    on_title: Option<Rc<dyn Fn(&str)>>,
    on_favicon: Option<Rc<dyn Fn(&str)>>,
    on_console: Option<Rc<dyn Fn(&str, &str)>>,
}

impl Outbox {
    pub fn new(
        send: impl Fn(&str, &[u8], u64, u64) -> Result<(), EventListenerError> + 'static,
    ) -> Self {
        Self {
            send: Rc::new(send),
            on_page: None,
            on_title: None,
            on_favicon: None,
            on_console: None,
        }
    }

    pub fn with_page(mut self, handler: impl Fn(&str) + 'static) -> Self {
        self.on_page = Some(Rc::new(handler));
        self
    }

    pub fn with_title(mut self, handler: impl Fn(&str) + 'static) -> Self {
        self.on_title = Some(Rc::new(handler));
        self
    }

    pub fn with_favicon(mut self, handler: impl Fn(&str) + 'static) -> Self {
        self.on_favicon = Some(Rc::new(handler));
        self
    }

    pub fn with_console(mut self, handler: impl Fn(&str, &str) + 'static) -> Self {
        self.on_console = Some(Rc::new(handler));
        self
    }

    pub fn send(
        &self,
        id: &str,
        bytes: &[u8],
        navigation_revision: u64,
        ipc_epoch: u64,
    ) -> Result<(), EventListenerError> {
        (self.send)(id, bytes, navigation_revision, ipc_epoch)
    }

    pub fn set_page(&self, url: &str) {
        if let Some(handler) = &self.on_page {
            handler(url);
        }
    }

    pub fn set_title(&self, title: &str) {
        if let Some(handler) = &self.on_title {
            handler(title);
        }
    }

    pub fn set_favicon(&self, url: &str) {
        if let Some(handler) = &self.on_favicon {
            handler(url);
        }
    }

    pub fn on_console(&self, level: &str, text: &str) {
        if let Some(handler) = &self.on_console {
            handler(level, text);
        }
    }
}

pub struct AssetReply(wry::RequestAsyncResponder);

impl From<wry::RequestAsyncResponder> for AssetReply {
    fn from(responder: wry::RequestAsyncResponder) -> Self {
        Self(responder)
    }
}

impl AssetReply {
    pub fn respond(self, status: u16, mime: &str, body: Vec<u8>) {
        let built = wry::http::Response::builder()
            .status(status)
            .header(wry::http::header::CONTENT_TYPE, mime)
            .header("x-content-type-options", "nosniff")
            .body(body);
        match built {
            Ok(response) => self.0.respond(response),
            Err(error) => {
                tracing::error!("vmux_page: an asset response would not build: {error}");
                self.fail("response invalid");
            }
        }
    }

    pub fn fail(self, reason: &str) {
        let response = wry::http::Response::builder()
            .status(500)
            .header(wry::http::header::CONTENT_TYPE, "text/plain")
            .body(reason.as_bytes().to_vec())
            .expect("a literal status and body always build");
        self.0.respond(response);
    }
}
