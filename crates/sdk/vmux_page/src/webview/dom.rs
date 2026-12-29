use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::mem;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::Waker;

use tracing::warn;
use wry::RequestAsyncResponder;
use wry::http::HeaderMap;

use crate::webview::dom_request::{DomRequest, QueuedDomRequest, RequestQueue};
use crate::webview::element::Element;
use crate::webview::embed::{Embedding, LifecycleSink, LifecycleUpdate, Outbox};
use crate::webview::event_selection::EventSelection;
use crate::webview::frame::{InitialFrame, PageFrame};
use crate::webview::measurement::{PendingReads, Slot};
use crate::{EventOutcome, EventRequest, PageDom};

use protocol::DeliveredFrame;
pub(crate) use protocol::{EventAdmission, FrameResponse};
#[cfg(test)]
use protocol::{
    FRAME_APPLIED, FRAME_CAPABILITY, FRAME_EPOCH, FRAME_FAILED, FramePoll, NAVIGATION_REVISION,
};
pub(crate) use surface::DeferredEvent;
use surface::{DeferredEvents, DeferredSends, SurfaceBridge, SurfaceHost};

mod protocol;
mod surface;
#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(crate) struct Dom {
    page: Rc<RefCell<PageDom>>,
    pub(crate) host: Rc<SurfaceHost>,
    pub(crate) reactor: vmux_task::TokioRuntime,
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
        let outcome = page.handle(event, element);
        *dom.selection.borrow_mut() = EventSelection::default();
        drop(page);
        dom.waker.wake_by_ref();
        (dom.lifecycle.0)(LifecycleUpdate::UiEventHandled);

        outcome
    }
}

impl Dom {
    pub(crate) fn mount(
        component: crate::PageComponent,
        instance: crate::Instance,
        embed: &Embedding,
        blocked: Rc<Cell<bool>>,
        reactor: vmux_task::TokioRuntime,
    ) -> Self {
        let requests = RequestQueue::from(embed);
        let reads = PendingReads::new(embed.lifecycle.clone());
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

        let mut page =
            PageDom::mount_with_host(component, instance, SurfaceBridge(host.clone()).into());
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

    pub(crate) fn interaction_epoch_changed(&self, previous_epoch: u64) {
        if let Some(stale) = self.parked.borrow_mut().take() {
            let _ = FrameResponse::from((self, stale));
        }
        self.requests.take();
        self.cancel_pending_reads();
        *self.selection.borrow_mut() = EventSelection::default();
        if self.blocked.get() {
            self.deferred_events.borrow_mut().events.clear();
            self.deferred_sends.borrow_mut().0.clear();
            self.waker.wake_by_ref();
            return;
        }
        let revision = self.navigation_revision.get();
        let deferred = self
            .deferred_events
            .borrow_mut()
            .take(revision, previous_epoch);
        for (event, selection) in deferred {
            let _ = EventOutcome::from((self, event, selection));
        }
        let sends = mem::take(&mut self.deferred_sends.borrow_mut().0);
        let epoch = self.ipc_epoch.get();
        for send in sends {
            if send.revision == revision
                && send.epoch == previous_epoch
                && let Err(error) = self.outbox.send(&send.id, &send.bytes, revision, epoch)
            {
                warn!(id = %send.id, %error, "deferred page subscription failed");
            }
        }
        self.waker.wake_by_ref();
    }

    pub(crate) fn remount(&self, component: crate::PageComponent, instance: crate::Instance) {
        self.deferred_sends.borrow_mut().0.clear();
        let revision = self.navigation_revision.get().wrapping_add(1).max(1);
        self.navigation_revision.set(revision);
        self.restart_rendering();
        self.host.listeners.borrow_mut().clear();
        self.host.typed_listeners.borrow_mut().clear();
        (self.lifecycle.0)(LifecycleUpdate::ListenersCleared);
        let _reactor = self.reactor.enter();
        let mut mounted =
            PageDom::mount_with_host(component, instance, SurfaceBridge(self.host.clone()).into());
        mounted.waker = self.waker.clone();
        *self.page.borrow_mut() = mounted;
        self.ready_requested.set(false);
        self.pending_instance.borrow_mut().take();
        self.deferred_events.borrow_mut().events.clear();
        (self.lifecycle.0)(LifecycleUpdate::Remounted);
        (self.lifecycle.0)(LifecycleUpdate::Navigated(revision));
        self.waker.wake_by_ref();
    }

    pub(crate) fn update_instance(&self, instance: crate::Instance) {
        self.deferred_sends.borrow_mut().0.clear();
        let revision = self.navigation_revision.get().wrapping_add(1).max(1);
        self.navigation_revision.set(revision);
        if let Some(stale) = self.parked.borrow_mut().take() {
            let _ = FrameResponse::from((self, stale));
        }
        self.requests.take();
        self.cancel_pending_reads();
        *self.selection.borrow_mut() = EventSelection::default();
        self.deferred_events.borrow_mut().events.clear();
        let _reactor = self.reactor.enter();
        if let Ok(mut page) = self.page.try_borrow_mut() {
            self.pending_instance.borrow_mut().take();
            page.update_instance(instance);
        } else {
            self.pending_instance.borrow_mut().replace(instance);
        }
        self.ready_requested.set(true);
        (self.lifecycle.0)(LifecycleUpdate::Navigated(revision));
        self.waker.wake_by_ref();
    }

    pub(crate) fn initial_frame(&self) -> InitialFrame {
        self.begin_document();
        self.remount_pending.set(false);
        let frame = self
            .next_frame()
            .expect("a new document produces an initial frame");
        let sequence = self.next_frame_sequence.get().wrapping_add(1).max(1);
        self.next_frame_sequence.set(sequence);
        let revision = self.navigation_revision.get();
        let epoch = self.ipc_epoch.get();
        let delivered = DeliveredFrame::from((&frame, sequence, revision, 0));
        *self.delivered_frame.borrow_mut() = Some(delivered);
        self.delivered_revision.set(revision);
        (self.lifecycle.0)(LifecycleUpdate::FrameDelivered(revision));
        let identity = (revision, sequence, epoch, self.frame_capability);
        InitialFrame::from((frame, identity, !self.blocked.get()))
    }

    fn begin_document(&self) {
        if !self.document_started.replace(true) {
            self.waker.wake_by_ref();
            return;
        }
        self.deferred_sends.borrow_mut().0.clear();
        let revision = self.navigation_revision.get().wrapping_add(1).max(1);
        self.navigation_revision.set(revision);
        self.restart_rendering();
        self.deferred_events.borrow_mut().events.clear();
        self.ready_requested.set(false);
        (self.lifecycle.0)(LifecycleUpdate::Remounted);
        (self.lifecycle.0)(LifecycleUpdate::Navigated(revision));
        self.waker.wake_by_ref();
    }

    fn page_flushed(&self) {
        if let Ok(mut page) = self.page.try_borrow_mut() {
            page.flushed();
        }
    }

    fn next_batch(&self) -> Option<Vec<u8>> {
        let _reactor = self.reactor.enter();
        let mut page = self.page.try_borrow_mut().ok()?;
        if let Some(instance) = self.pending_instance.borrow_mut().take() {
            page.update_instance(instance);
        }
        let batch = if self.mounted.get() {
            page.render()
        } else {
            self.mounted.set(true);
            Some(page.rebuild())
        };
        drop(page);
        if self.ready_requested.replace(false) {
            (self.lifecycle.0)(LifecycleUpdate::Ready(self.navigation_revision.get()));
        }
        batch
    }

    fn next_frame(&self) -> Option<PageFrame> {
        let edits = self.next_batch();
        if self.remount_pending.get() && edits.is_none() {
            return None;
        }
        let mut requests = self.requests.take();
        if self.remount_pending.replace(false) {
            requests.insert(
                0,
                QueuedDomRequest::from((&self.requests, DomRequest::Remount)),
            );
        }
        let revision_changed = self.delivered_revision.get() != self.navigation_revision.get();
        if edits.is_none() && requests.is_empty() && !revision_changed {
            return None;
        }
        Some(PageFrame::from((requests, edits.unwrap_or_default())))
    }

    pub(crate) fn cancel_pending_reads(&self) {
        let mut slots = self.reads.slots.borrow_mut();
        if slots.is_empty() {
            return;
        }
        let mut wakers = Vec::new();
        for (_, slot) in slots.drain() {
            if let Slot::Asked(Some(waker)) = slot {
                wakers.push(waker);
            }
        }
        drop(slots);
        (self.reads.lifecycle.0)(LifecycleUpdate::MeasurementsCleared);
        for waker in wakers {
            waker.wake();
        }
    }

    pub(crate) fn admit_event(&self, headers: &HeaderMap) -> EventAdmission {
        EventAdmission::from((
            headers,
            self.navigation_revision.get(),
            self.ipc_epoch.get(),
            self.blocked.get(),
        ))
    }

    fn restart_rendering(&self) {
        if let Some(stale) = self.parked.borrow_mut().take() {
            let _ = FrameResponse::from((self, stale));
        }
        let abandoned = self.delivered_frame.borrow_mut().take().is_some();
        self.delivered_revision.set(0);
        if abandoned {
            self.page_flushed();
        }
        self.requests.take();
        self.cancel_pending_reads();
        *self.selection.borrow_mut() = EventSelection::default();
        self.remount_pending.set(true);
        self.mounted.set(false);
    }

    pub(crate) fn deliver(&self, id: &str, payload: &[u8]) -> bool {
        let _reactor = self.reactor.enter();
        let Ok(mut borrowed) = self.host.listeners.try_borrow_mut() else {
            warn!("vmux_page: a host emit arrived while the page was registering listeners");
            return false;
        };
        let Some(mut registered) = borrowed.remove(id) else {
            return false;
        };
        drop(borrowed);
        if registered.is_empty() {
            return false;
        }
        registered.retain_mut(|listener| listener(payload));
        self.host.waker.wake_by_ref();
        (self.host.lifecycle.0)(LifecycleUpdate::HostEventDelivered);
        if let Ok(mut borrowed) = self.host.listeners.try_borrow_mut() {
            if let Some(mut added) = borrowed.remove(id) {
                registered.append(&mut added);
            }
            if !registered.is_empty() {
                borrowed.insert(id.to_string(), registered);
            }
        }
        true
    }
}
