use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::mem;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::Waker;

use tracing::warn;
use wry::RequestAsyncResponder;
use wry::http::HeaderMap;

use crate::page_dom::DomRebound;
use crate::webview::dom_request::{DomRequest, QueuedDomRequest, RequestQueue, TakenDomRequests};
use crate::webview::element::Element;
use crate::webview::embed::{Embedding, LifecycleSink, LifecycleUpdate, Outbox};
use crate::webview::event_selection::EventSelection;
use crate::webview::frame::{InitialFrame, PageFrame};
use crate::webview::measurement::{PendingReads, Slot};
use crate::{Dom as PageDom, EventOutcome, EventRequest};

use protocol::DeliveredFrame;
pub(crate) use protocol::{EventAdmission, FrameResponse};
#[cfg(test)]
use protocol::{
    FRAME_APPLIED, FRAME_CAPABILITY, FRAME_EPOCH, FRAME_FAILED, FramePoll, FramePollAccepted,
    FramePollAcknowledged, NAVIGATION_REVISION,
};
pub(crate) use surface::DeferredEvent;
use surface::{DeferredEvents, DeferredSends, SurfaceBridge, SurfaceHost, TakenDeferredEvents};

mod protocol;
mod surface;
#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(crate) struct Dom {
    page: Rc<RefCell<PageDom>>,
    pub(crate) host: Rc<SurfaceHost>,
    pub(crate) reactor: vmux_ecs::AsyncRuntime,
    waker: Waker,
    selection: Rc<RefCell<EventSelection>>,
    requests: RequestQueue,
    pub(crate) reads: PendingReads,
    lifecycle: LifecycleSink,
    mounted: Rc<Cell<bool>>,
    parked: Rc<RefCell<Option<RequestAsyncResponder>>>,
    pending_instance: Rc<RefCell<Option<crate::Instance>>>,
    pub(crate) navigation_revision: Rc<Cell<u64>>,
    pub(crate) ipc_epoch: Rc<Cell<u64>>,
    delivered_revision: Rc<Cell<u64>>,
    delivered_frame: Rc<RefCell<Option<DeliveredFrame>>>,
    next_frame_sequence: Rc<Cell<u64>>,
    pub(crate) frame_capability: u64,
    blocked: Rc<Cell<bool>>,
    ready_requested: Rc<Cell<bool>>,
    pub(crate) deferred_events: Rc<RefCell<DeferredEvents>>,
    deferred_sends: Rc<RefCell<DeferredSends>>,
    outbox: Outbox,
    document_started: Rc<Cell<bool>>,
    remount_pending: Rc<Cell<bool>>,
}

static NEXT_FRAME_CAPABILITY: AtomicU64 = AtomicU64::new(0);

impl From<(&Dom, EventRequest, EventSelection)> for EventOutcome {
    fn from((dom, event, selection): (&Dom, EventRequest, EventSelection)) -> Self {
        let event = dioxus_html::HtmlEvent::from(event);
        let _reactor = dom.reactor.enter();
        let Ok(mut page) = dom.page.try_borrow_mut() else {
            warn!("vmux_page: an event arrived while the page was rendering");
            return Self::default();
        };

        *dom.selection.borrow_mut() = selection;
        let element = Element {
            node: event.element,
            requests: dom.requests.clone(),
            reads: dom.reads.clone(),
        };
        let outcome = Self::from((&mut *page, event, element));
        *dom.selection.borrow_mut() = EventSelection::default();
        drop(page);
        dom.waker.wake_by_ref();
        (dom.lifecycle.0)(LifecycleUpdate::UiEventHandled);

        outcome
    }
}

impl
    From<(
        crate::PageComponent,
        crate::Instance,
        &Embedding,
        Rc<Cell<bool>>,
        vmux_ecs::AsyncRuntime,
    )> for Dom
{
    fn from(
        (component, instance, embed, blocked, reactor): (
            crate::PageComponent,
            crate::Instance,
            &Embedding,
            Rc<Cell<bool>>,
            vmux_ecs::AsyncRuntime,
        ),
    ) -> Self {
        let requests = RequestQueue::from(embed);
        let reads = PendingReads::from(embed.lifecycle.clone());
        let selection: Rc<RefCell<EventSelection>> = Rc::default();
        let ready_requested = Rc::new(Cell::new(false));
        let deferred_sends = Rc::new(RefCell::new(DeferredSends::default()));
        let host = Rc::new(SurfaceHost {
            outbox: embed.outbox.clone(),
            listeners: Rc::new(RefCell::new(HashMap::new())),
            typed_listeners: Rc::new(RefCell::new(HashMap::new())),
            requests: requests.clone(),
            reads: reads.clone(),
            selection: selection.clone(),
            lifecycle: embed.lifecycle.clone(),
            navigation_revision: embed.navigation_revision.clone(),
            ipc_epoch: embed.ipc_epoch.clone(),
            blocked: blocked.clone(),
            ready_requested: ready_requested.clone(),
            deferred_sends: deferred_sends.clone(),
            waker: embed.waker.clone(),
        });
        (embed.lifecycle.0)(LifecycleUpdate::Mounted);
        let cap = NEXT_FRAME_CAPABILITY.fetch_add(1, Ordering::AcqRel);

        let mut page = PageDom::from((component, instance, SurfaceBridge(host.clone()).into()));
        page.waker = embed.waker.clone();
        Self {
            page: Rc::new(RefCell::new(page)),
            host,
            reactor,
            waker: embed.waker.clone(),
            selection,
            requests,
            reads,
            lifecycle: embed.lifecycle.clone(),
            mounted: Rc::default(),
            parked: Rc::default(),
            pending_instance: Rc::default(),
            navigation_revision: embed.navigation_revision.clone(),
            ipc_epoch: embed.ipc_epoch.clone(),
            delivered_revision: Rc::default(),
            delivered_frame: Rc::default(),
            next_frame_sequence: Rc::default(),
            frame_capability: cap.wrapping_add(1).max(1),
            blocked,
            ready_requested,
            deferred_events: Rc::default(),
            deferred_sends,
            outbox: embed.outbox.clone(),
            document_started: Rc::default(),
            remount_pending: Rc::default(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DomInteractionEpoch;

impl From<(&Dom, u64)> for DomInteractionEpoch {
    fn from((dom, previous_epoch): (&Dom, u64)) -> Self {
        if let Some(stale) = dom.parked.borrow_mut().take() {
            let _ = FrameResponse::from((dom, stale));
        }
        let _ = TakenDomRequests::from(&dom.requests);
        let _ = CancelledReads::from(dom);
        *dom.selection.borrow_mut() = EventSelection::default();
        if dom.blocked.get() {
            dom.deferred_events.borrow_mut().events.clear();
            dom.deferred_sends.borrow_mut().0.clear();
            dom.waker.wake_by_ref();
            return Self;
        }
        let revision = dom.navigation_revision.get();
        let deferred = TakenDeferredEvents::from((
            &mut *dom.deferred_events.borrow_mut(),
            revision,
            previous_epoch,
        ))
        .0;
        for (event, selection) in deferred {
            let _ = EventOutcome::from((dom, event, selection));
        }
        let sends = mem::take(&mut dom.deferred_sends.borrow_mut().0);
        let epoch = dom.ipc_epoch.get();
        for send in sends {
            if send.revision == revision
                && send.epoch == previous_epoch
                && let Err(error) = (dom.outbox.send)(&send.id, &send.bytes, revision, epoch)
            {
                warn!(id = %send.id, %error, "deferred page subscription failed");
            }
        }
        dom.waker.wake_by_ref();
        Self
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DomRemounted;

impl From<(&Dom, crate::PageComponent, crate::Instance)> for DomRemounted {
    fn from((dom, component, instance): (&Dom, crate::PageComponent, crate::Instance)) -> Self {
        dom.deferred_sends.borrow_mut().0.clear();
        let revision = dom.navigation_revision.get().wrapping_add(1).max(1);
        dom.navigation_revision.set(revision);
        let _ = RestartedRendering::from(dom);
        dom.host.listeners.borrow_mut().clear();
        dom.host.typed_listeners.borrow_mut().clear();
        (dom.lifecycle.0)(LifecycleUpdate::ListenersCleared);
        let _reactor = dom.reactor.enter();
        let mut mounted =
            PageDom::from((component, instance, SurfaceBridge(dom.host.clone()).into()));
        mounted.waker = dom.waker.clone();
        *dom.page.borrow_mut() = mounted;
        dom.ready_requested.set(false);
        dom.pending_instance.borrow_mut().take();
        dom.deferred_events.borrow_mut().events.clear();
        (dom.lifecycle.0)(LifecycleUpdate::Remounted);
        (dom.lifecycle.0)(LifecycleUpdate::Navigated(revision));
        dom.waker.wake_by_ref();
        Self
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DomInstanceUpdated;

impl From<(&Dom, crate::Instance)> for DomInstanceUpdated {
    fn from((dom, instance): (&Dom, crate::Instance)) -> Self {
        dom.deferred_sends.borrow_mut().0.clear();
        let revision = dom.navigation_revision.get().wrapping_add(1).max(1);
        dom.navigation_revision.set(revision);
        if let Some(stale) = dom.parked.borrow_mut().take() {
            let _ = FrameResponse::from((dom, stale));
        }
        let _ = TakenDomRequests::from(&dom.requests);
        let _ = CancelledReads::from(dom);
        *dom.selection.borrow_mut() = EventSelection::default();
        dom.deferred_events.borrow_mut().events.clear();
        let _reactor = dom.reactor.enter();
        if let Ok(mut page) = dom.page.try_borrow_mut() {
            dom.pending_instance.borrow_mut().take();
            let _ = DomRebound::from((&mut *page, instance));
        } else {
            dom.pending_instance.borrow_mut().replace(instance);
        }
        dom.ready_requested.set(true);
        (dom.lifecycle.0)(LifecycleUpdate::Navigated(revision));
        dom.waker.wake_by_ref();
        Self
    }
}

impl From<&Dom> for InitialFrame {
    fn from(dom: &Dom) -> Self {
        let _ = DocumentStarted::from(dom);
        dom.remount_pending.set(false);
        let frame = NextFrame::from(dom)
            .0
            .expect("a new document produces an initial frame");
        let sequence = dom.next_frame_sequence.get().wrapping_add(1).max(1);
        dom.next_frame_sequence.set(sequence);
        let revision = dom.navigation_revision.get();
        let epoch = dom.ipc_epoch.get();
        let delivered = DeliveredFrame::from((&frame, sequence, revision, 0));
        *dom.delivered_frame.borrow_mut() = Some(delivered);
        dom.delivered_revision.set(revision);
        (dom.lifecycle.0)(LifecycleUpdate::FrameDelivered(revision));
        let identity = (revision, sequence, epoch, dom.frame_capability);
        Self::from((frame, identity, !dom.blocked.get()))
    }
}

#[derive(Clone, Copy)]
struct DocumentStarted;

impl From<&Dom> for DocumentStarted {
    fn from(dom: &Dom) -> Self {
        if !dom.document_started.replace(true) {
            dom.waker.wake_by_ref();
            return Self;
        }
        dom.deferred_sends.borrow_mut().0.clear();
        let revision = dom.navigation_revision.get().wrapping_add(1).max(1);
        dom.navigation_revision.set(revision);
        let _ = RestartedRendering::from(dom);
        dom.deferred_events.borrow_mut().events.clear();
        dom.ready_requested.set(false);
        (dom.lifecycle.0)(LifecycleUpdate::Remounted);
        (dom.lifecycle.0)(LifecycleUpdate::Navigated(revision));
        dom.waker.wake_by_ref();
        Self
    }
}

struct NextBatch(Option<Vec<u8>>);

impl From<&Dom> for NextBatch {
    fn from(dom: &Dom) -> Self {
        let _reactor = dom.reactor.enter();
        let Ok(mut page) = dom.page.try_borrow_mut() else {
            return Self(None);
        };
        if let Some(instance) = dom.pending_instance.borrow_mut().take() {
            let _ = DomRebound::from((&mut *page, instance));
        }
        let batch = if dom.mounted.get() {
            Option::<Vec<u8>>::from(&mut *page)
        } else {
            dom.mounted.set(true);
            Some(Vec::<u8>::from(&mut *page))
        };
        drop(page);
        if dom.ready_requested.replace(false) {
            (dom.lifecycle.0)(LifecycleUpdate::Ready(dom.navigation_revision.get()));
        }
        Self(batch)
    }
}

pub(super) struct NextFrame(pub(super) Option<PageFrame>);

impl From<&Dom> for NextFrame {
    fn from(dom: &Dom) -> Self {
        let edits = NextBatch::from(dom).0;
        if dom.remount_pending.get() && edits.is_none() {
            return Self(None);
        }
        let mut requests = TakenDomRequests::from(&dom.requests).0;
        if dom.remount_pending.replace(false) {
            requests.insert(
                0,
                QueuedDomRequest::from((&dom.requests, DomRequest::Remount)),
            );
        }
        let revision_changed = dom.delivered_revision.get() != dom.navigation_revision.get();
        if edits.is_none() && requests.is_empty() && !revision_changed {
            return Self(None);
        }
        Self(Some(PageFrame::from((requests, edits.unwrap_or_default()))))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CancelledReads;

impl From<&Dom> for CancelledReads {
    fn from(dom: &Dom) -> Self {
        let mut slots = dom.reads.slots.borrow_mut();
        if slots.is_empty() {
            return Self;
        }
        let mut wakers = Vec::new();
        for (_, slot) in slots.drain() {
            if let Slot::Asked(Some(waker)) = slot {
                wakers.push(waker);
            }
        }
        drop(slots);
        (dom.reads.lifecycle.0)(LifecycleUpdate::MeasurementsCleared);
        for waker in wakers {
            waker.wake();
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct RestartedRendering;

impl From<&Dom> for RestartedRendering {
    fn from(dom: &Dom) -> Self {
        if let Some(stale) = dom.parked.borrow_mut().take() {
            let _ = FrameResponse::from((dom, stale));
        }
        let abandoned = dom.delivered_frame.borrow_mut().take().is_some();
        dom.delivered_revision.set(0);
        if abandoned && let Ok(mut page) = dom.page.try_borrow_mut() {
            page.unflushed = false;
        }
        let _ = TakenDomRequests::from(&dom.requests);
        let _ = CancelledReads::from(dom);
        *dom.selection.borrow_mut() = EventSelection::default();
        dom.remount_pending.set(true);
        dom.mounted.set(false);
        Self
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DomDelivered(pub(crate) bool);

impl From<(&Dom, &str, &[u8])> for DomDelivered {
    fn from((dom, id, payload): (&Dom, &str, &[u8])) -> Self {
        let _reactor = dom.reactor.enter();
        let Ok(mut borrowed) = dom.host.listeners.try_borrow_mut() else {
            warn!("vmux_page: a host emit arrived while the page was registering listeners");
            return Self(false);
        };
        let Some(mut registered) = borrowed.remove(id) else {
            return Self(false);
        };
        drop(borrowed);
        if registered.is_empty() {
            return Self(false);
        }
        registered.retain_mut(|listener| listener(payload));
        dom.host.waker.wake_by_ref();
        (dom.host.lifecycle.0)(LifecycleUpdate::HostEventDelivered);
        if let Ok(mut borrowed) = dom.host.listeners.try_borrow_mut() {
            if let Some(mut added) = borrowed.remove(id) {
                registered.append(&mut added);
            }
            if !registered.is_empty() {
                borrowed.insert(id.to_string(), registered);
            }
        }
        Self(true)
    }
}

impl From<(&Dom, &HeaderMap)> for EventAdmission {
    fn from((dom, headers): (&Dom, &HeaderMap)) -> Self {
        Self::from((
            headers,
            dom.navigation_revision.get(),
            dom.ipc_epoch.get(),
            dom.blocked.get(),
        ))
    }
}
