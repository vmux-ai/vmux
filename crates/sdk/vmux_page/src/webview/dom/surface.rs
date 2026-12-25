use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::task::Waker;

use vmux_api::BinEvent;
use vmux_ui::hooks::EventListenerError;
use vmux_ui::transport::{
    BytesListener, DismissAnswer, DismissWatch, HostBinding, HostEffect, HostMeasurement, PageHost,
    TextOffsetAnswer, TypedListener,
};

use crate::EventRequest;
use crate::webview::dom_request::{DomRequest, RequestQueue};
use crate::webview::embed::{LifecycleSink, LifecycleUpdate, Outbox};
use crate::webview::event_selection::EventSelection;
use crate::webview::measurement::{Measurement, PendingReads};

type ListenerMap<L> = Rc<RefCell<HashMap<String, Vec<L>>>>;
pub(super) type Listeners = ListenerMap<BytesListener>;
pub(super) type TypedListeners = ListenerMap<TypedListener>;

pub(super) struct DeferredEvent {
    pub(super) revision: u64,
    pub(super) epoch: u64,
    pub(super) event: EventRequest,
    pub(super) selection: EventSelection,
}

pub(super) struct DeferredSend {
    pub(super) id: String,
    pub(super) bytes: Vec<u8>,
    pub(super) revision: u64,
    pub(super) epoch: u64,
}

#[derive(Default)]
pub(super) struct DeferredSends(VecDeque<DeferredSend>);

impl DeferredSends {
    pub(super) fn push(&mut self, send: DeferredSend) {
        if let Some(index) = self.0.iter().position(|pending| pending.id == send.id) {
            self.0[index] = send;
            return;
        }
        if self.0.len() == DeferredEvents::LIMIT {
            self.0.pop_front();
        }
        self.0.push_back(send);
    }

    pub(super) fn take(&mut self, revision: u64, epoch: u64) -> Vec<DeferredSend> {
        let mut current = Vec::new();
        for send in std::mem::take(&mut self.0) {
            if send.revision == revision && send.epoch == epoch {
                current.push(send);
            }
        }
        current
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

#[derive(Default)]
pub(super) struct DeferredEvents {
    pub(super) events: VecDeque<DeferredEvent>,
}

impl DeferredEvents {
    pub(super) const LIMIT: usize = 256;

    pub(super) fn push(&mut self, deferred: DeferredEvent) {
        if let Some(index) = self
            .events
            .iter()
            .position(|current| current.event.coalesces_with(&deferred.event))
        {
            self.events[index] = deferred;
            return;
        }
        if self.events.len() == Self::LIMIT {
            self.events.pop_front();
        }
        self.events.push_back(deferred);
    }

    pub(super) fn take(
        &mut self,
        revision: u64,
        epoch: u64,
    ) -> Vec<(EventRequest, EventSelection)> {
        std::mem::take(&mut self.events)
            .into_iter()
            .filter(|deferred| deferred.revision == revision && deferred.epoch == epoch)
            .map(|deferred| (deferred.event, deferred.selection))
            .collect()
    }

    pub(super) fn clear(&mut self) {
        self.events.clear();
    }
}

pub(super) struct SurfaceHost {
    pub(super) outbox: Outbox,
    pub(super) listeners: Listeners,
    pub(super) typed_listeners: TypedListeners,
    pub(super) requests: RequestQueue,
    pub(super) reads: PendingReads,
    pub(super) selection: Rc<RefCell<EventSelection>>,
    pub(super) lifecycle: LifecycleSink,
    pub(super) navigation_revision: Rc<Cell<u64>>,
    pub(super) ipc_epoch: Rc<Cell<u64>>,
    pub(super) blocked: Rc<Cell<bool>>,
    pub(super) ready_requested: Rc<Cell<bool>>,
    pub(super) deferred_sends: Rc<RefCell<DeferredSends>>,
    pub(super) waker: Waker,
}

impl SurfaceHost {
    pub(super) fn deliver(
        self: &Rc<Self>,
        reactor: &tokio::runtime::Handle,
        id: &str,
        payload: &[u8],
    ) -> bool {
        Self::dispatch(
            &self.listeners,
            reactor,
            &self.waker,
            &self.lifecycle,
            id,
            |listener| listener(payload),
        )
    }

    pub(super) fn deliver_typed(
        self: &Rc<Self>,
        reactor: &tokio::runtime::Handle,
        id: &str,
        value: &dyn std::any::Any,
    ) -> bool {
        Self::dispatch(
            &self.typed_listeners,
            reactor,
            &self.waker,
            &self.lifecycle,
            id,
            |listener| listener(value),
        )
    }

    pub(super) fn clear_listeners(&self) {
        self.listeners.borrow_mut().clear();
        self.typed_listeners.borrow_mut().clear();
    }

    fn dispatch<L>(
        listeners: &ListenerMap<L>,
        reactor: &tokio::runtime::Handle,
        waker: &Waker,
        lifecycle: &LifecycleSink,
        id: &str,
        mut call: impl FnMut(&mut L) -> bool,
    ) -> bool {
        let _reactor = reactor.enter();
        let Ok(mut borrowed) = listeners.try_borrow_mut() else {
            tracing::warn!(
                "vmux_page: a host emit arrived while the page was registering listeners"
            );
            return false;
        };
        let Some(mut registered) = borrowed.remove(id) else {
            return false;
        };
        drop(borrowed);
        if registered.is_empty() {
            return false;
        }
        registered.retain_mut(|listener| call(listener));
        waker.wake_by_ref();
        lifecycle.update(LifecycleUpdate::HostEventDelivered);
        if let Ok(mut borrowed) = listeners.try_borrow_mut() {
            if let Some(mut added) = borrowed.remove(id) {
                registered.append(&mut added);
            }
            if !registered.is_empty() {
                borrowed.insert(id.to_string(), registered);
            }
        }
        true
    }

    fn request(&self, request: DomRequest) {
        self.requests.push(request);
    }

    fn wait_dismiss(measurement: Measurement, requests: RequestQueue) -> DismissAnswer {
        let guard = WatchCancelGuard {
            token: measurement.token,
            requests,
            completed: false,
        };
        Box::pin(async move {
            let mut guard = guard;
            let result = measurement.await;
            guard.completed = true;
            matches!(result, Ok([flag, ..]) if flag > 0.5)
        })
    }
}

impl TryFrom<HostEffect> for DomRequest {
    type Error = HostEffect;

    fn try_from(effect: HostEffect) -> Result<Self, Self::Error> {
        Ok(match effect {
            HostEffect::Focus { element } => Self::Focus { element },
            HostEffect::ShowPopover { element } => Self::ShowPopover { element },
            HostEffect::ScrollIntoView { element } => Self::ScrollIntoView { element },
            HostEffect::ScrollIntoViewVertical { element } => {
                Self::ScrollIntoViewVertical { element }
            }
            HostEffect::RevealFirstRendered { elements, centered } => Self::RevealElement {
                elements,
                block: if centered { "center" } else { "nearest" },
            },
            HostEffect::ScrollTo { element, top } => Self::ScrollTo {
                element,
                top,
                behavior: "instant",
            },
            HostEffect::ScrollToSmooth { element, top } => Self::ScrollTo {
                element,
                top,
                behavior: "smooth",
            },
            HostEffect::ScrollSection {
                container,
                element,
                behavior,
            } => Self::ScrollSection {
                container,
                element,
                behavior: if behavior == dioxus_html::ScrollBehavior::Smooth {
                    "smooth"
                } else {
                    "instant"
                },
            },
            HostEffect::AnimateHeight {
                element,
                duration_ms,
            } => Self::AnimateHeight {
                element,
                duration_ms: duration_ms.min(vmux_ui::motion::Motion::MAX_MS),
            },
            HostEffect::AnimateLayout {
                element,
                duration_ms,
            } => Self::AnimateLayout {
                element,
                duration_ms: duration_ms.min(vmux_ui::motion::Motion::MAX_MS),
            },
            HostEffect::PreserveScroll => Self::PreserveScroll,
            HostEffect::SelectText { element } => Self::SelectAll { element },
            HostEffect::ToggleMedia { element } => Self::ToggleMedia { element },
            HostEffect::OfferText { element } => Self::OfferText { element },
            HostEffect::PlaceCaret { element, byte } => Self::PlaceCaret { element, byte },
            HostEffect::CaretToEnd { element } => Self::CaretToEnd { element },
            HostEffect::RunScript { script } => Self::RunScript { script },
            other => return Err(other),
        })
    }
}

pub(super) struct SurfaceBridge(pub(super) Rc<SurfaceHost>);

impl SurfaceBridge {
    fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        let host = &self.0;
        if id == vmux_api::PageReady::id() {
            tracing::info!(
                "vmux_page: page ready requested revision={} epoch={}",
                host.navigation_revision.get(),
                host.ipc_epoch.get(),
            );
            host.ready_requested.set(true);
            host.waker.wake_by_ref();
            return Ok(());
        }
        if host.blocked.get() {
            return Err(EventListenerError::Unsupported);
        }
        host.outbox.send(
            id,
            bytes,
            host.navigation_revision.get(),
            host.ipc_epoch.get(),
        )
    }

    fn send_deferred(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        let host = &self.0;
        if !host.blocked.get() || id == vmux_api::PageReady::id() {
            return self.send(id, bytes);
        }
        host.deferred_sends.borrow_mut().push(DeferredSend {
            id: id.to_string(),
            bytes: bytes.to_vec(),
            revision: host.navigation_revision.get(),
            epoch: host.ipc_epoch.get(),
        });
        host.waker.wake_by_ref();
        Ok(())
    }

    fn listen(&self, id: &str, on_bytes: BytesListener) -> Result<(), EventListenerError> {
        let host = &self.0;
        let mut listeners = host
            .listeners
            .try_borrow_mut()
            .map_err(|_| EventListenerError::Unsupported)?;
        listeners.entry(id.to_string()).or_default().push(on_bytes);
        host.lifecycle.update(LifecycleUpdate::ListenerRegistered);
        Ok(())
    }

    fn listen_typed(&self, id: &str, on_value: TypedListener) -> Result<bool, EventListenerError> {
        let mut listeners = self
            .0
            .typed_listeners
            .try_borrow_mut()
            .map_err(|_| EventListenerError::Unsupported)?;
        listeners.entry(id.to_string()).or_default().push(on_value);
        Ok(true)
    }

    fn measure(&self, query: HostMeasurement) -> TextOffsetAnswer {
        let measurement = self.0.reads.ask();
        let request = match query {
            HostMeasurement::TextOffsetAt { element, x, y } => DomRequest::TextOffsetAtPoint {
                element,
                token: measurement.token,
                x,
                y,
            },
            HostMeasurement::SectionAtTop { container } => DomRequest::SectionAtTop {
                element: container,
                token: measurement.token,
            },
        };
        self.0.request(request);
        Box::pin(async move {
            let [value, _, _, _] = measurement.await.ok()?;
            Some(value.max(0.0) as u32)
        })
    }

    fn watch_dismiss(&self, watch: DismissWatch) -> DismissAnswer {
        let measurement = self.0.reads.ask_watch();
        let token = measurement.token;
        let request = match watch {
            DismissWatch::Window => DomRequest::WatchWindowDismiss { token },
            DismissWatch::Outside {
                element,
                open_attribute,
            } => DomRequest::WatchOutsideDismiss {
                token,
                element,
                open_attribute,
            },
            DismissWatch::Dropdown { popup, activation } => DomRequest::WatchDropdownDismiss {
                token,
                element: popup,
                activation,
            },
        };
        self.0.request(request);
        SurfaceHost::wait_dismiss(measurement, self.0.requests.clone())
    }
}

impl From<SurfaceBridge> for HostBinding {
    fn from(SurfaceBridge(host): SurfaceBridge) -> Self {
        let send_bridge = SurfaceBridge(Rc::clone(&host));
        let deferred_bridge = SurfaceBridge(Rc::clone(&host));
        let listen_bridge = SurfaceBridge(Rc::clone(&host));
        let typed_bridge = SurfaceBridge(Rc::clone(&host));
        let effect_host = Rc::clone(&host);
        let measure_bridge = SurfaceBridge(Rc::clone(&host));
        let dismiss_bridge = SurfaceBridge(Rc::clone(&host));
        let revision_host = Rc::clone(&host);
        let field_host = Rc::clone(&host);
        let doc_host = host;
        HostBinding::new(PageHost {
            send: Box::new(move |id, bytes| send_bridge.send(id, bytes)),
            send_deferred: Some(Box::new(move |id, bytes| {
                deferred_bridge.send_deferred(id, bytes)
            })),
            listen: Box::new(move |id, on_bytes| listen_bridge.listen(id, on_bytes)),
            listen_typed: Some(Box::new(move |id, on_value| {
                typed_bridge.listen_typed(id, on_value)
            })),
            effect: Some(Box::new(move |effect| match DomRequest::try_from(effect) {
                Ok(request) => effect_host.request(request),
                Err(HostEffect::ShowDropdownPopover { element }) => {
                    effect_host
                        .lifecycle
                        .update(LifecycleUpdate::DropdownOpened);
                    effect_host.request(DomRequest::ShowPopover { element });
                }
                Err(HostEffect::WriteClipboard { text }) => {
                    #[cfg(feature = "host")]
                    vmux_ecs::clipboard::Clipboard::write(text);
                    #[cfg(not(feature = "host"))]
                    let _ = text;
                }
                Err(_) => {}
            })),
            measure: Some(Box::new(move |query| measure_bridge.measure(query))),
            watch_dismiss: Some(Box::new(move |watch| dismiss_bridge.watch_dismiss(watch))),
            navigation_revision: Some(Box::new(move || revision_host.navigation_revision.get())),
            field_selection: Some(Box::new(move |element_id| {
                field_host.selection.borrow().in_field(element_id)
            })),
            document_has_selection: Some(Box::new(move || {
                doc_host.selection.borrow().in_document()
            })),
            resolves_keys: true,
        })
    }
}

struct WatchCancelGuard {
    token: u64,
    requests: RequestQueue,
    completed: bool,
}

impl Drop for WatchCancelGuard {
    fn drop(&mut self) {
        if !self.completed {
            self.requests
                .push(DomRequest::CancelWatch { token: self.token });
        }
    }
}
