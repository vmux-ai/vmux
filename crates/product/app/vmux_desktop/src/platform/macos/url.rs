use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_winit::{EventLoopProxyWrapper, WinitUserEvent};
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
        if let Some(mtm) = MainThreadMarker::new() {
            let buffer = UrlBuffer::default();
            let allocated = mtm
                .alloc::<VmuxUrlEventHandler>()
                .set_ivars(UrlHandlerIvars {
                    buffer: buffer.clone(),
                });
            let handler: Retained<VmuxUrlEventHandler> =
                unsafe { msg_send![super(allocated), init] };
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
            app.world_mut()
                .insert_non_send(MacOsUrlHandler { handler, buffer });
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
    let proxy = (**proxy).clone();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    });
    handler.buffer.clone().extend([wake]);
}

fn drain(handler: Option<NonSend<MacOsUrlHandler>>, mut opened: MessageWriter<ExternalUrlOpened>) {
    let Some(handler) = handler else {
        return;
    };
    for url in Vec::<String>::from(&handler.buffer) {
        opened.write(ExternalUrlOpened(url));
    }
}

struct UrlBuffer {
    queue: Arc<Mutex<VecDeque<String>>>,
    proxy: Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>,
}

impl Default for UrlBuffer {
    fn default() -> Self {
        Self {
            queue: Arc::new(Mutex::new(VecDeque::new())),
            proxy: Arc::new(Mutex::new(None)),
        }
    }
}

impl Clone for UrlBuffer {
    fn clone(&self) -> Self {
        Self {
            queue: Arc::clone(&self.queue),
            proxy: Arc::clone(&self.proxy),
        }
    }
}

impl Extend<String> for UrlBuffer {
    fn extend<T: IntoIterator<Item = String>>(&mut self, iter: T) {
        let mut pushed = false;
        if let Ok(mut queue) = self.queue.lock() {
            for url in iter {
                if url.is_empty() {
                    continue;
                }
                if queue.len() >= MAX_QUEUED_URLS {
                    queue.pop_front();
                }
                queue.push_back(url);
                pushed = true;
            }
        }
        if pushed && let Some(wake) = self.proxy.lock().ok().and_then(|guard| guard.clone()) {
            wake();
        }
    }
}

impl Extend<Arc<dyn Fn() + Send + Sync>> for UrlBuffer {
    fn extend<T: IntoIterator<Item = Arc<dyn Fn() + Send + Sync>>>(&mut self, iter: T) {
        let Some(wake) = iter.into_iter().last() else {
            return;
        };
        if let Ok(mut guard) = self.proxy.lock() {
            *guard = Some(Arc::clone(&wake));
        }
        let has_pending = self
            .queue
            .lock()
            .ok()
            .is_some_and(|queue| !queue.is_empty());
        if has_pending {
            wake();
        }
    }
}

impl From<&UrlBuffer> for Vec<String> {
    fn from(buffer: &UrlBuffer) -> Self {
        let Ok(mut queue) = buffer.queue.lock() else {
            return Self::new();
        };
        queue.drain(..).collect()
    }
}

struct UrlHandlerIvars {
    buffer: UrlBuffer,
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
            self.ivars().buffer.clone().extend([raw.to_string()]);
        }
    }
);

struct MacOsUrlHandler {
    handler: Retained<VmuxUrlEventHandler>,
    buffer: UrlBuffer,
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
        let mut buffer = UrlBuffer::default();
        let wakes = Arc::new(AtomicUsize::new(0));
        buffer.extend(["vmux://run?prompt=ColdStart".to_string()]);
        assert_eq!(wakes.load(Ordering::SeqCst), 0);

        let counter = Arc::clone(&wakes);
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        buffer.extend([wake]);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert_eq!(
            Vec::<String>::from(&buffer),
            vec!["vmux://run?prompt=ColdStart".to_string()]
        );
    }

    #[test]
    fn attaching_proxy_with_empty_queue_does_not_wake_spuriously() {
        let mut buffer = UrlBuffer::default();
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&wakes);
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });

        buffer.extend([wake]);
        assert_eq!(wakes.load(Ordering::SeqCst), 0);

        buffer.extend(["vmux://open?url=https://vmux.ai".to_string()]);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn queue_drops_oldest_entries_beyond_capacity_and_ignores_empty_urls() {
        let mut buffer = UrlBuffer::default();
        buffer.extend([String::new()]);
        for index in 0..(MAX_QUEUED_URLS + 2) {
            buffer.extend([format!("vmux://run?prompt={index}")]);
        }
        let drained = Vec::<String>::from(&buffer);
        assert_eq!(drained.len(), MAX_QUEUED_URLS);
        assert_eq!(
            drained.first().map(String::as_str),
            Some("vmux://run?prompt=2")
        );
    }
}
