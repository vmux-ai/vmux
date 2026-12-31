use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::mem;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use vmux_api::BinEvent;
#[cfg(feature = "host")]
use vmux_ecs::clipboard::Clipboard;
use vmux_ui::hooks::EventListenerError;
use vmux_ui::motion::Motion;
use vmux_ui::transport::{
    BytesListener, DismissWatch, HostBinding, HostEffect, HostMeasurement, PageHost, TypedListener,
};

use crate::EventRequest;
use crate::webview::dom_request::{DomRequest, RequestQueue};
use crate::webview::embed::{LifecycleSink, LifecycleUpdate, Outbox};
use crate::webview::event_selection::EventSelection;
use crate::webview::measurement::{Measurement, PendingReads};

type ListenerMap<L> = Rc<RefCell<HashMap<String, Vec<L>>>>;
pub(super) type Listeners = ListenerMap<BytesListener>;
pub(super) type TypedListeners = ListenerMap<TypedListener>;

pub(crate) struct DeferredEvent {
    pub(crate) revision: u64,
    pub(crate) epoch: u64,
    pub(crate) event: EventRequest,
    pub(crate) selection: EventSelection,
}

pub(super) struct DeferredSend {
    pub(super) id: String,
    pub(super) bytes: Vec<u8>,
    pub(super) revision: u64,
    pub(super) epoch: u64,
}

#[derive(Default)]
pub(super) struct DeferredSends(pub(super) VecDeque<DeferredSend>);

impl Extend<DeferredSend> for DeferredSends {
    fn extend<T: IntoIterator<Item = DeferredSend>>(&mut self, iter: T) {
        for send in iter {
            if let Some(index) = self.0.iter().position(|pending| pending.id == send.id) {
                self.0[index] = send;
                continue;
            }
            if self.0.len() == DeferredEvents::LIMIT {
                self.0.pop_front();
            }
            self.0.push_back(send);
        }
    }
}

#[derive(Default)]
pub(crate) struct DeferredEvents {
    pub(super) events: VecDeque<DeferredEvent>,
}

impl DeferredEvents {
    pub(super) const LIMIT: usize = 256;
}

impl Extend<DeferredEvent> for DeferredEvents {
    fn extend<T: IntoIterator<Item = DeferredEvent>>(&mut self, iter: T) {
        for deferred in iter {
            if let Some(index) = self.events.iter().position(|current| {
                current.event.0.element == deferred.event.0.element
                    && current.event.0.name == deferred.event.0.name
            }) {
                self.events[index] = deferred;
                continue;
            }
            if self.events.len() == Self::LIMIT {
                self.events.pop_front();
            }
            self.events.push_back(deferred);
        }
    }
}

pub(super) struct TakenDeferredEvents(pub(super) Vec<(EventRequest, EventSelection)>);

impl From<(&mut DeferredEvents, u64, u64)> for TakenDeferredEvents {
    fn from((deferred, revision, epoch): (&mut DeferredEvents, u64, u64)) -> Self {
        Self(
            mem::take(&mut deferred.events)
                .into_iter()
                .filter(|item| item.revision == revision && item.epoch == epoch)
                .map(|item| (item.event, item.selection))
                .collect(),
        )
    }
}

pub(crate) struct SurfaceHost {
    pub(super) outbox: Outbox,
    pub(super) listeners: Listeners,
    pub(crate) typed_listeners: TypedListeners,
    pub(super) requests: RequestQueue,
    pub(super) reads: PendingReads,
    pub(super) selection: Rc<RefCell<EventSelection>>,
    pub(crate) lifecycle: LifecycleSink,
    pub(super) navigation_revision: Rc<Cell<u64>>,
    pub(super) ipc_epoch: Rc<Cell<u64>>,
    pub(super) blocked: Rc<Cell<bool>>,
    pub(super) ready_requested: Rc<Cell<bool>>,
    pub(super) deferred_sends: Rc<RefCell<DeferredSends>>,
    pub(crate) waker: Waker,
}

impl From<(HostMeasurement, u64)> for DomRequest {
    fn from((query, token): (HostMeasurement, u64)) -> Self {
        match query {
            HostMeasurement::TextOffsetAt { element, x, y } => Self::TextOffsetAtPoint {
                element,
                token,
                x,
                y,
            },
            HostMeasurement::SectionAtTop { container } => Self::SectionAtTop {
                element: container,
                token,
            },
        }
    }
}

impl From<(DismissWatch, u64)> for DomRequest {
    fn from((watch, token): (DismissWatch, u64)) -> Self {
        match watch {
            DismissWatch::Window => Self::WatchWindowDismiss { token },
            DismissWatch::Outside {
                element,
                open_attribute,
            } => Self::WatchOutsideDismiss {
                token,
                element,
                open_attribute,
            },
            DismissWatch::Dropdown { popup, activation } => Self::WatchDropdownDismiss {
                token,
                element: popup,
                activation,
            },
        }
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
                duration_ms: duration_ms.min(Motion::MAX_MS),
            },
            HostEffect::AnimateLayout {
                element,
                duration_ms,
            } => Self::AnimateLayout {
                element,
                duration_ms: duration_ms.min(Motion::MAX_MS),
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

impl From<(&SurfaceHost, &str, &[u8])> for DeferredSend {
    fn from((host, id, bytes): (&SurfaceHost, &str, &[u8])) -> Self {
        Self {
            id: id.to_string(),
            bytes: bytes.to_vec(),
            revision: host.navigation_revision.get(),
            epoch: host.ipc_epoch.get(),
        }
    }
}

impl Extend<HostEffect> for &SurfaceHost {
    fn extend<T: IntoIterator<Item = HostEffect>>(&mut self, iter: T) {
        for effect in iter {
            match DomRequest::try_from(effect) {
                Ok(request) => (&self.requests).extend([request]),
                Err(HostEffect::ShowDropdownPopover { element }) => {
                    (self.lifecycle.0)(LifecycleUpdate::DropdownOpened);
                    (&self.requests).extend([DomRequest::ShowPopover { element }]);
                }
                Err(HostEffect::WriteClipboard { text }) => {
                    #[cfg(feature = "host")]
                    Clipboard::write(text);
                    #[cfg(not(feature = "host"))]
                    let _ = text;
                }
                Err(_) => {}
            }
        }
    }
}

impl From<(&SurfaceHost, DismissWatch)> for WatchCancelGuard {
    fn from((host, watch): (&SurfaceHost, DismissWatch)) -> Self {
        let measurement = Measurement::from((&host.reads, false));
        (&host.requests).extend([DomRequest::from((watch, measurement.token))]);
        Self {
            measurement,
            requests: host.requests.clone(),
            completed: false,
        }
    }
}

pub(super) struct SurfaceBridge(pub(super) Rc<SurfaceHost>);

impl From<SurfaceBridge> for HostBinding {
    fn from(SurfaceBridge(host): SurfaceBridge) -> Self {
        let send_host = Rc::clone(&host);
        let deferred_host = Rc::clone(&host);
        let listen_host = Rc::clone(&host);
        let typed_host = Rc::clone(&host);
        let effect_host = Rc::clone(&host);
        let measure_host = Rc::clone(&host);
        let dismiss_host = Rc::clone(&host);
        let revision_host = Rc::clone(&host);
        let field_host = Rc::clone(&host);
        let send_direct = |host: &SurfaceHost, id: &str, bytes: &[u8]| {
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
            (host.outbox.send)(
                id,
                bytes,
                host.navigation_revision.get(),
                host.ipc_epoch.get(),
            )
        };
        HostBinding::from(PageHost {
            send: Box::new(move |id, bytes| send_direct(&send_host, id, bytes)),
            send_deferred: Some(Box::new(move |id, bytes| {
                if !deferred_host.blocked.get() || id == vmux_api::PageReady::id() {
                    return send_direct(&deferred_host, id, bytes);
                }
                let send = DeferredSend::from((&*deferred_host, id, bytes));
                deferred_host.deferred_sends.borrow_mut().extend([send]);
                deferred_host.waker.wake_by_ref();
                Ok(())
            })),
            listen: Box::new(move |id, on_bytes| {
                let mut listeners = listen_host
                    .listeners
                    .try_borrow_mut()
                    .map_err(|_| EventListenerError::Unsupported)?;
                listeners.entry(id.to_string()).or_default().push(on_bytes);
                (listen_host.lifecycle.0)(LifecycleUpdate::ListenerRegistered);
                Ok(())
            }),
            listen_typed: Some(Box::new(move |id, on_value| {
                let mut listeners = typed_host
                    .typed_listeners
                    .try_borrow_mut()
                    .map_err(|_| EventListenerError::Unsupported)?;
                listeners.entry(id.to_string()).or_default().push(on_value);
                Ok(true)
            })),
            effect: Some(Box::new(move |effect| (&*effect_host).extend([effect]))),
            measure: Some(Box::new(move |query| {
                let measurement = Measurement::from((&measure_host.reads, true));
                (&measure_host.requests).extend([DomRequest::from((query, measurement.token))]);
                Box::pin(async move {
                    let [value, _, _, _] = measurement.await.ok()?;
                    Some(value.max(0.0) as u32)
                })
            })),
            watch_dismiss: Some(Box::new(move |watch| {
                Box::pin(WatchCancelGuard::from((&*dismiss_host, watch)))
            })),
            navigation_revision: Some(Box::new(move || revision_host.navigation_revision.get())),
            field_selection: Some(Box::new(move |element_id| {
                match &field_host.selection.borrow().field {
                    Some((id, start, end)) if id == element_id => (*start, *end),
                    _ => (0, 0),
                }
            })),
            document_has_selection: Some(Box::new(move || host.selection.borrow().document)),
            resolves_keys: true,
        })
    }
}

struct WatchCancelGuard {
    measurement: Measurement,
    requests: RequestQueue,
    completed: bool,
}

impl Future for WatchCancelGuard {
    type Output = bool;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        match Pin::new(&mut this.measurement).poll(context) {
            Poll::Ready(result) => {
                this.completed = true;
                Poll::Ready(matches!(result, Ok([flag, ..]) if flag > 0.5))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

impl Drop for WatchCancelGuard {
    fn drop(&mut self) {
        if !self.completed {
            (&self.requests).extend([DomRequest::CancelWatch {
                token: self.measurement.token,
            }]);
        }
    }
}
