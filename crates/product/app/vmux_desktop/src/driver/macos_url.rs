use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use bevy::winit::{EventLoopProxy, WinitUserEvent};
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{
    MainThreadMarker, NSAppleEventDescriptor, NSAppleEventManager, NSObjectProtocol,
};

const K_INTERNET_EVENT_CLASS: u32 = 0x4755_524c;
const K_AE_GET_URL: u32 = 0x4755_524c;
const KEY_DIRECT_OBJECT: u32 = 0x2d2d_2d2d;
const MAX_QUEUED_URLS: usize = 32;

pub(crate) struct UrlHandlerIvars {
    queue: Arc<Mutex<VecDeque<String>>>,
    proxy: Option<EventLoopProxy<WinitUserEvent>>,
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
            let url = raw.to_string();
            if url.is_empty() {
                return;
            }
            if let Ok(mut queue) = self.ivars().queue.lock() {
                if queue.len() >= MAX_QUEUED_URLS {
                    queue.pop_front();
                }
                queue.push_back(url);
            }
            if let Some(proxy) = &self.ivars().proxy {
                let _ = proxy.send_event(WinitUserEvent::WakeUp);
            }
        }
    }
);

pub(crate) struct MacOsUrlHandler {
    handler: Retained<VmuxUrlEventHandler>,
    queue: Arc<Mutex<VecDeque<String>>>,
}

impl MacOsUrlHandler {
    pub(crate) fn install(proxy: Option<EventLoopProxy<WinitUserEvent>>) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let allocated = mtm
            .alloc::<VmuxUrlEventHandler>()
            .set_ivars(UrlHandlerIvars {
                queue: Arc::clone(&queue),
                proxy,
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
        Some(Self { handler, queue })
    }

    pub(crate) fn drain(&self) -> Vec<String> {
        let Ok(mut queue) = self.queue.lock() else {
            return Vec::new();
        };
        queue.drain(..).collect()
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
