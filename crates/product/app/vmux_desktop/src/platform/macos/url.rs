use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use bevy::winit::{EventLoopProxy, EventLoopProxyWrapper, WinitUserEvent};
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{
    MainThreadMarker, NSAppleEventDescriptor, NSAppleEventManager, NSObjectProtocol,
};

use crate::deep_link::{DeepLinkProcessSet, ExternalUrlOpened};

const K_INTERNET_EVENT_CLASS: u32 = 0x4755_524c;
const K_AE_GET_URL: u32 = 0x4755_524c;
const KEY_DIRECT_OBJECT: u32 = 0x2d2d_2d2d;
const MAX_QUEUED_URLS: usize = 32;

pub(crate) struct MacosDeepLinkPlugin;

impl Plugin for MacosDeepLinkPlugin {
    fn build(&self, app: &mut App) {
        if let Some(handler) = MacOsUrlHandler::install(None) {
            app.world_mut().insert_non_send(handler);
        }
        app.add_systems(Startup, attach_proxy)
            .add_systems(Update, drain.before(DeepLinkProcessSet));
    }
}

fn attach_proxy(
    proxy: Option<Res<EventLoopProxyWrapper>>,
    handler: Option<NonSend<MacOsUrlHandler>>,
) {
    let (Some(proxy), Some(handler)) = (proxy, handler) else {
        return;
    };
    handler.attach_proxy((**proxy).clone());
}

fn drain(handler: Option<NonSend<MacOsUrlHandler>>, mut opened: MessageWriter<ExternalUrlOpened>) {
    let Some(handler) = handler else {
        return;
    };
    for url in handler.drain() {
        opened.write(ExternalUrlOpened(url));
    }
}

struct UrlBuffer<W> {
    queue: Arc<Mutex<VecDeque<String>>>,
    proxy: Arc<Mutex<Option<W>>>,
}

impl<W> Clone for UrlBuffer<W> {
    fn clone(&self) -> Self {
        Self {
            queue: Arc::clone(&self.queue),
            proxy: Arc::clone(&self.proxy),
        }
    }
}

trait UrlBufferOps<W> {
    fn create(proxy: Option<W>) -> Self;

    fn push(&self, url: String, wake: impl FnOnce(&W));

    fn attach(&self, proxy: W, wake: impl FnOnce(&W));

    fn drain(&self) -> Vec<String>;
}

impl<W: Clone> UrlBufferOps<W> for UrlBuffer<W> {
    fn create(proxy: Option<W>) -> Self {
        Self {
            queue: Arc::new(Mutex::new(VecDeque::new())),
            proxy: Arc::new(Mutex::new(proxy)),
        }
    }

    fn push(&self, url: String, wake: impl FnOnce(&W)) {
        if url.is_empty() {
            return;
        }
        if let Ok(mut queue) = self.queue.lock() {
            if queue.len() >= MAX_QUEUED_URLS {
                queue.pop_front();
            }
            queue.push_back(url);
        }
        let target = self.proxy.lock().ok().and_then(|guard| guard.clone());
        if let Some(proxy) = target {
            wake(&proxy);
        }
    }

    fn attach(&self, proxy: W, wake: impl FnOnce(&W)) {
        if let Ok(mut guard) = self.proxy.lock() {
            *guard = Some(proxy.clone());
        }
        let has_pending = self
            .queue
            .lock()
            .ok()
            .is_some_and(|queue| !queue.is_empty());
        if has_pending {
            wake(&proxy);
        }
    }

    fn drain(&self) -> Vec<String> {
        let Ok(mut queue) = self.queue.lock() else {
            return Vec::new();
        };
        queue.drain(..).collect()
    }
}

struct UrlHandlerIvars {
    buffer: UrlBuffer<EventLoopProxy<WinitUserEvent>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = UrlHandlerIvars]
    struct VmuxUrlEventHandler;

    unsafe impl NSObjectProtocol for VmuxUrlEventHandler {}

    impl VmuxUrlEventHandler {
        #[unsafe(method(handleGetURLEvent:withReplyEvent:))]
        fn handle_get_url(
            &self,
            event: &NSAppleEventDescriptor,
            _reply: &NSAppleEventDescriptor,
        ) {
            let descriptor: Option<Retained<NSAppleEventDescriptor>> =
                unsafe { msg_send![event, paramDescriptorForKeyword: KEY_DIRECT_OBJECT] };
            let Some(descriptor) = descriptor else {
                return;
            };
            let Some(raw) = descriptor.stringValue() else {
                return;
            };
            self.ivars().buffer.push(raw.to_string(), |proxy| {
                let _ = proxy.send_event(WinitUserEvent::WakeUp);
            });
        }
    }
);

struct MacOsUrlHandler {
    handler: Retained<VmuxUrlEventHandler>,
    buffer: UrlBuffer<EventLoopProxy<WinitUserEvent>>,
}

trait MacOsUrlHandlerOps: Sized {
    fn install(proxy: Option<EventLoopProxy<WinitUserEvent>>) -> Option<Self>;

    fn attach_proxy(&self, proxy: EventLoopProxy<WinitUserEvent>);

    fn drain(&self) -> Vec<String>;
}

impl MacOsUrlHandlerOps for MacOsUrlHandler {
    fn install(proxy: Option<EventLoopProxy<WinitUserEvent>>) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let buffer = UrlBuffer::create(proxy);
        let allocated = mtm
            .alloc::<VmuxUrlEventHandler>()
            .set_ivars(UrlHandlerIvars {
                buffer: buffer.clone(),
            });
        let handler: Retained<VmuxUrlEventHandler> = unsafe { msg_send![super(allocated), init] };
        let manager = NSAppleEventManager::sharedAppleEventManager();
        let (): () = unsafe {
            msg_send![
                &manager,
                setEventHandler: &*handler,
                andSelector: sel!(handleGetURLEvent:withReplyEvent:),
                forEventClass: K_INTERNET_EVENT_CLASS,
                andEventID: K_AE_GET_URL,
            ]
        };
        Some(Self { handler, buffer })
    }

    fn attach_proxy(&self, proxy: EventLoopProxy<WinitUserEvent>) {
        self.buffer.attach(proxy, |proxy| {
            let _ = proxy.send_event(WinitUserEvent::WakeUp);
        });
    }

    fn drain(&self) -> Vec<String> {
        self.buffer.drain()
    }
}

impl Drop for MacOsUrlHandler {
    fn drop(&mut self) {
        let _ = &self.handler;
        let manager = NSAppleEventManager::sharedAppleEventManager();
        let (): () = unsafe {
            msg_send![
                &manager,
                removeEventHandlerForEventClass: K_INTERNET_EVENT_CLASS,
                andEventID: K_AE_GET_URL,
            ]
        };
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn cold_start_urls_wake_when_proxy_attaches() {
        let buffer: UrlBuffer<Arc<AtomicUsize>> = UrlBuffer::create(None);
        let wakes = Arc::new(AtomicUsize::new(0));
        buffer.push("vmux://run?prompt=ColdStart".to_string(), |count| {
            count.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(wakes.load(Ordering::SeqCst), 0);

        buffer.attach(Arc::clone(&wakes), |count| {
            count.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert_eq!(
            buffer.drain(),
            vec!["vmux://run?prompt=ColdStart".to_string()]
        );
    }

    #[test]
    fn attaching_proxy_with_empty_queue_does_not_wake_spuriously() {
        let buffer: UrlBuffer<Arc<AtomicUsize>> = UrlBuffer::create(None);
        let wakes = Arc::new(AtomicUsize::new(0));

        buffer.attach(Arc::clone(&wakes), |count| {
            count.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(wakes.load(Ordering::SeqCst), 0);

        buffer.push("vmux://open?url=https://vmux.ai".to_string(), |count| {
            count.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn queue_drops_oldest_entries_beyond_capacity_and_ignores_empty_urls() {
        let buffer: UrlBuffer<Arc<AtomicUsize>> = UrlBuffer::create(None);
        buffer.push(String::new(), |_| {});
        for index in 0..(MAX_QUEUED_URLS + 2) {
            buffer.push(format!("vmux://run?prompt={index}"), |_| {});
        }
        let drained = buffer.drain();
        assert_eq!(drained.len(), MAX_QUEUED_URLS);
        assert_eq!(
            drained.first().map(String::as_str),
            Some("vmux://run?prompt=2")
        );
    }
}
