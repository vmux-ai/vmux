use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use tracing::warn;
use vmux_ui::transport::{HostScope, PageHost};

use crate::webview::dom_request::{DomRequest, RequestQueue};
use crate::webview::element::Element;
use crate::webview::embed::{Embedding, LifecycleSink, LifecycleUpdate, Outbox, Wake};
use crate::webview::event_selection::EventSelection;
use crate::webview::frame::{InitialFrame, PageFrame};
use crate::webview::measurement::PendingReads;
use crate::{EventOutcome, EventRequest, PageDom};

use protocol::{
    DeliveredFrame, EventAdmission, FRAME_CAPABILITY, FRAME_EPOCH, FramePoll, FrameResponse,
    NAVIGATION_REVISION,
};
#[cfg(test)]
use protocol::{FRAME_APPLIED, FRAME_FAILED};
use surface::{DeferredEvent, DeferredEvents, DeferredSends, Listeners, SurfaceHost};

mod protocol;
mod surface;
#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(crate) struct Dom {
    page: Rc<RefCell<PageDom>>,
    host: Rc<dyn PageHost>,
    reactor: &'static tokio::runtime::Runtime,
    waker: Rc<dyn Wake>,
    selection: Rc<RefCell<EventSelection>>,
    listeners: Listeners,
    requests: RequestQueue,
    reads: PendingReads,
    lifecycle: Rc<dyn LifecycleSink>,
    mounted: Rc<Cell<bool>>,
    parked: Rc<RefCell<Option<wry::RequestAsyncResponder>>>,
    pending_instance: Rc<RefCell<Option<crate::Instance>>>,
    navigation_revision: Rc<Cell<u64>>,
    ipc_epoch: Rc<Cell<u64>>,
    delivered_revision: Rc<Cell<u64>>,
    delivered_frame: Rc<RefCell<Option<DeliveredFrame>>>,
    next_frame_sequence: Rc<Cell<u64>>,
    frame_capability: u64,
    blocked: Rc<Cell<bool>>,
    ready_requested: Rc<Cell<bool>>,
    deferred_events: Rc<RefCell<DeferredEvents>>,
    deferred_sends: Rc<RefCell<DeferredSends>>,
    outbox: Rc<dyn Outbox>,
    document_started: Rc<Cell<bool>>,
    remount_pending: Rc<Cell<bool>>,
}

static NEXT_FRAME_CAPABILITY: AtomicU64 = AtomicU64::new(0);

impl Dom {
    pub(crate) fn mount(
        component: crate::PageComponent,
        instance: crate::Instance,
        embed: &Embedding,
        blocked: Rc<Cell<bool>>,
    ) -> Self {
        let listeners: Listeners = Rc::new(RefCell::new(HashMap::new()));
        let requests =
            RequestQueue::new(embed.ipc_epoch.clone(), embed.navigation_revision.clone());
        let reads = PendingReads::new(embed.lifecycle.clone());
        let selection: Rc<RefCell<EventSelection>> = Rc::default();
        let navigation_revision = embed.navigation_revision.clone();
        let ready_requested = Rc::new(Cell::new(false));
        let deferred_sends = Rc::new(RefCell::new(DeferredSends::default()));
        let host: Rc<dyn PageHost> = Rc::new(SurfaceHost {
            outbox: embed.outbox.clone(),
            listeners: listeners.clone(),
            requests: requests.clone(),
            reads: reads.clone(),
            selection: selection.clone(),
            lifecycle: embed.lifecycle.clone(),
            navigation_revision: navigation_revision.clone(),
            ipc_epoch: embed.ipc_epoch.clone(),
            blocked: blocked.clone(),
            ready_requested: ready_requested.clone(),
            deferred_sends: deferred_sends.clone(),
            waker: embed.waker.clone(),
        });
        embed.lifecycle.update(LifecycleUpdate::Mounted);
        let _host = HostScope::enter(host.clone());

        Self {
            page: Rc::new(RefCell::new(PageDom::mount(component, instance))),
            host,
            reactor: SurfaceHost::reactor(),
            waker: embed.waker.clone(),
            selection,
            listeners,
            requests,
            reads,
            lifecycle: embed.lifecycle.clone(),
            mounted: Rc::new(Cell::new(false)),
            parked: Rc::new(RefCell::new(None)),
            pending_instance: Rc::new(RefCell::new(None)),
            navigation_revision,
            ipc_epoch: embed.ipc_epoch.clone(),
            delivered_revision: Rc::new(Cell::new(0)),
            delivered_frame: Rc::new(RefCell::new(None)),
            next_frame_sequence: Rc::new(Cell::new(0)),
            frame_capability: NEXT_FRAME_CAPABILITY
                .fetch_add(1, Ordering::AcqRel)
                .wrapping_add(1)
                .max(1),
            blocked,
            ready_requested,
            deferred_events: Rc::default(),
            deferred_sends,
            outbox: embed.outbox.clone(),
            document_started: Rc::new(Cell::new(false)),
            remount_pending: Rc::new(Cell::new(false)),
        }
    }

    pub(crate) fn reads(&self) -> PendingReads {
        self.reads.clone()
    }

    pub(crate) fn navigation_revision(&self) -> Rc<Cell<u64>> {
        self.navigation_revision.clone()
    }

    pub(crate) fn frame_capability(&self) -> u64 {
        self.frame_capability
    }

    pub(crate) fn interaction_epoch_changed(&self, previous_epoch: u64) {
        self.cancel_parked_poll();
        self.clear_transient_requests();
        if self.blocked.get() {
            self.deferred_events.borrow_mut().clear();
            self.deferred_sends.borrow_mut().clear();
            self.waker.wake();
            return;
        }
        let revision = self.navigation_revision.get();
        let deferred = self
            .deferred_events
            .borrow_mut()
            .take(revision, previous_epoch);
        for (event, selection) in deferred {
            self.handle_event(event, selection);
        }
        let sends = self
            .deferred_sends
            .borrow_mut()
            .take(revision, previous_epoch);
        for send in sends {
            if let Err(error) =
                self.outbox
                    .send(&send.id, &send.bytes, revision, self.ipc_epoch.get())
            {
                warn!(id = %send.id, %error, "deferred page subscription failed");
            }
        }
        self.waker.wake();
    }

    pub(crate) fn remount(&self, component: crate::PageComponent, instance: crate::Instance) {
        let revision = self.next_navigation_revision();
        self.restart_rendering();
        self.listeners.borrow_mut().clear();
        self.lifecycle.update(LifecycleUpdate::ListenersCleared);
        let _reactor = self.reactor.enter();
        let _host = HostScope::enter(self.host.clone());
        *self.page.borrow_mut() = PageDom::mount(component, instance);
        self.ready_requested.set(false);
        self.pending_instance.borrow_mut().take();
        self.deferred_events.borrow_mut().clear();
        self.lifecycle.update(LifecycleUpdate::Remounted);
        self.lifecycle.update(LifecycleUpdate::Navigated(revision));
        self.waker.wake();
    }

    pub(crate) fn update_instance(&self, instance: crate::Instance) {
        let revision = self.next_navigation_revision();
        self.cancel_parked_poll();
        self.clear_transient_requests();
        self.deferred_events.borrow_mut().clear();
        let _reactor = self.reactor.enter();
        let _host = HostScope::enter(self.host.clone());
        if let Ok(mut page) = self.page.try_borrow_mut() {
            self.pending_instance.borrow_mut().take();
            page.update_instance(instance);
        } else {
            self.pending_instance.borrow_mut().replace(instance);
        }
        self.ready_requested.set(true);
        self.lifecycle.update(LifecycleUpdate::Navigated(revision));
        self.waker.wake();
    }

    pub(crate) fn initial_frame(&self) -> InitialFrame {
        self.begin_document();
        self.remount_pending.set(false);
        let frame = self
            .next_frame()
            .expect("a new document produces an initial frame");
        let sequence = self.next_sequence();
        let identity = self.stamp_frame(&frame, sequence, 0);
        InitialFrame::new(frame, identity, !self.blocked.get())
    }

    fn begin_document(&self) {
        if !self.document_started.replace(true) {
            self.waker.wake();
            return;
        }
        let revision = self.next_navigation_revision();
        self.restart_rendering();
        self.deferred_events.borrow_mut().clear();
        self.ready_requested.set(false);
        self.lifecycle.update(LifecycleUpdate::Remounted);
        self.lifecycle.update(LifecycleUpdate::Navigated(revision));
        self.waker.wake();
    }

    fn next_navigation_revision(&self) -> u64 {
        self.deferred_sends.borrow_mut().clear();
        let revision = self.navigation_revision.get().wrapping_add(1).max(1);
        self.navigation_revision.set(revision);
        revision
    }

    fn page_flushed(&self) {
        let _host = HostScope::enter(self.host.clone());
        if let Ok(mut page) = self.page.try_borrow_mut() {
            page.flushed();
        }
    }

    fn next_batch(&self) -> Option<Vec<u8>> {
        let _reactor = self.reactor.enter();
        let _host = HostScope::enter(self.host.clone());
        let mut page = self.page.try_borrow_mut().ok()?;
        if let Some(instance) = self.pending_instance.borrow_mut().take() {
            page.update_instance(instance);
        }
        let task_waker = self.waker.task_waker();
        let batch = if self.mounted.get() {
            page.render_with_waker(&task_waker)
        } else {
            self.mounted.set(true);
            let batch = page.rebuild_with_waker(&task_waker);
            Some(batch)
        };
        drop(page);
        if self.ready_requested.replace(false) {
            self.lifecycle
                .update(LifecycleUpdate::Ready(self.navigation_revision.get()));
        }
        batch
    }

    fn rebuild_batch(&self) -> Vec<u8> {
        let _reactor = self.reactor.enter();
        let _host = HostScope::enter(self.host.clone());
        self.reads.clear();
        *self.selection.borrow_mut() = EventSelection::default();
        let mut page = self.page.borrow_mut();
        if let Some(instance) = self.pending_instance.borrow_mut().take() {
            page.update_instance(instance);
        }
        let task_waker = self.waker.task_waker();
        let batch = page.rebuild_with_waker(&task_waker);
        self.mounted.set(true);
        drop(page);
        if self.ready_requested.replace(false) {
            self.lifecycle
                .update(LifecycleUpdate::Ready(self.navigation_revision.get()));
        }
        batch
    }

    pub(crate) fn serve_edits(
        &self,
        request: &wry::http::Request<Vec<u8>>,
        responder: wry::RequestAsyncResponder,
    ) {
        let Some(poll) = FramePoll::from(request) else {
            warn!(
                "vmux_page: invalid edits poll revision={:?} epoch={:?} capability={:?}",
                request.headers().get(NAVIGATION_REVISION),
                request.headers().get(FRAME_EPOCH),
                request.headers().get(FRAME_CAPABILITY),
            );
            self.refuse_poll(responder);
            return;
        };
        if !poll.accepted_by(self) {
            warn!(
                "vmux_page: stale edits poll revision={} epoch={} capability={} expected_revision={} expected_epoch={} expected_capability={}",
                poll.revision,
                poll.epoch,
                poll.capability,
                self.navigation_revision.get(),
                self.ipc_epoch.get(),
                self.frame_capability,
            );
            self.refuse_poll(responder);
            return;
        }
        if poll.acknowledged.is_some() && !poll.acknowledge(self) {
            self.refuse_poll(responder);
            return;
        }
        if let Some(sequence) = poll.failed {
            let Some(failure) =
                DeliveredFrame::record_failure(&mut self.delivered_frame.borrow_mut(), sequence)
            else {
                self.refuse_poll(responder);
                return;
            };
            if failure.1 >= 3 {
                self.restart_rendering();
                self.lifecycle
                    .update(LifecycleUpdate::FrameFailed(failure.0));
                FrameResponse::new(responder).conflict();
                return;
            }
            let mut requests = vec![self.requests.stamp(DomRequest::Remount)];
            requests.extend(failure.2);
            requests.extend(self.requests.take());
            let frame = PageFrame::new(requests, self.rebuild_batch());
            self.lifecycle.update(LifecycleUpdate::FramePending);
            self.respond_attempt(responder, frame, sequence, failure.1);
            return;
        }
        if let Some(stale) = self.parked.borrow_mut().take() {
            self.refuse_poll(stale);
        }
        if self.delivered_frame.borrow().is_some() {
            self.refuse_poll(responder);
            return;
        }
        *self.parked.borrow_mut() = Some(responder);
        self.lifecycle.update(LifecycleUpdate::FramePending);
        self.flush_to_page();
    }

    pub(crate) fn flush_to_page(&self) {
        if self.parked.borrow().is_none() || self.delivered_frame.borrow().is_some() {
            return;
        }
        let Some(frame) = self.next_frame() else {
            return;
        };
        let Some(responder) = self.parked.borrow_mut().take() else {
            return;
        };
        let sequence = self.next_sequence();
        self.respond_attempt(responder, frame, sequence, 0);
    }

    fn next_frame(&self) -> Option<PageFrame> {
        let edits = self.next_batch();
        if self.remount_pending.get() && edits.is_none() {
            return None;
        }
        let mut requests = self.requests.take();
        if self.remount_pending.replace(false) {
            requests.insert(0, self.requests.stamp(DomRequest::Remount));
        }
        let revision_changed = self.delivered_revision.get() != self.navigation_revision.get();
        if edits.is_none() && requests.is_empty() && !revision_changed {
            return None;
        }
        Some(PageFrame::new(requests, edits.unwrap_or_default()))
    }

    pub(crate) fn cancel_pending_reads(&self) {
        self.reads.clear();
    }

    pub(crate) fn answer_event(
        &self,
        request: &wry::http::Request<Vec<u8>>,
        responder: wry::RequestAsyncResponder,
    ) {
        let headers = request.headers();
        let selection = EventSelection::from(headers);
        let outcome = match self.admit_event(headers) {
            EventAdmission::Accepted(event) => {
                let outcome = self.handle_event(event, selection);
                self.flush_to_page();
                outcome
            }
            EventAdmission::Deferred(event) => {
                self.deferred_events.borrow_mut().push(DeferredEvent {
                    revision: self.navigation_revision.get(),
                    epoch: self.ipc_epoch.get(),
                    event,
                    selection,
                });
                EventOutcome::unreadable()
            }
            EventAdmission::Refused => EventOutcome::refused(),
            EventAdmission::Invalid => EventOutcome::unreadable(),
        };
        FrameResponse::new(responder).json(outcome.response_bytes());
    }

    fn admit_event(&self, headers: &wry::http::HeaderMap) -> EventAdmission {
        EventAdmission::admit(
            headers,
            self.navigation_revision.get(),
            self.ipc_epoch.get(),
            self.blocked.get(),
        )
    }

    fn refuse_poll(&self, responder: wry::RequestAsyncResponder) {
        let sequence = self
            .delivered_frame
            .borrow()
            .as_ref()
            .map_or(0, |frame| frame.sequence);
        FrameResponse::new(responder).refuse(
            self.navigation_revision.get(),
            self.ipc_epoch.get(),
            self.frame_capability,
            sequence,
        );
    }

    fn invalidate_delivered_frame(&self) -> bool {
        self.cancel_parked_poll();
        let abandoned = self.delivered_frame.borrow_mut().take().is_some();
        self.delivered_revision.set(0);
        if !abandoned {
            return false;
        }
        self.page_flushed();
        self.rebuild_from_scratch();
        true
    }

    fn cancel_parked_poll(&self) {
        if let Some(stale) = self.parked.borrow_mut().take() {
            self.refuse_poll(stale);
        }
    }

    fn restart_rendering(&self) {
        if !self.invalidate_delivered_frame() {
            self.rebuild_from_scratch();
        }
    }

    fn rebuild_from_scratch(&self) {
        self.clear_transient_requests();
        self.remount_pending.set(true);
        self.mounted.set(false);
    }

    fn clear_transient_requests(&self) {
        self.requests.take();
        self.reads.clear();
        *self.selection.borrow_mut() = EventSelection::default();
    }

    fn next_sequence(&self) -> u64 {
        let sequence = self.next_frame_sequence.get().wrapping_add(1).max(1);
        self.next_frame_sequence.set(sequence);
        sequence
    }

    fn respond_attempt(
        &self,
        responder: wry::RequestAsyncResponder,
        frame: PageFrame,
        sequence: u64,
        failures: u8,
    ) {
        let identity = self.stamp_frame(&frame, sequence, failures);
        FrameResponse::new(responder).frame(frame, Some(identity));
    }

    fn stamp_frame(&self, frame: &PageFrame, sequence: u64, failures: u8) -> (u64, u64, u64, u64) {
        let revision = self.navigation_revision.get();
        let epoch = self.ipc_epoch.get();
        self.delivered_frame
            .borrow_mut()
            .replace(DeliveredFrame::from_frame(
                frame, sequence, revision, failures,
            ));
        self.delivered_revision.set(revision);
        self.lifecycle
            .update(LifecycleUpdate::FrameDelivered(revision));
        (revision, sequence, epoch, self.frame_capability)
    }

    fn handle_event(&self, event: EventRequest, selection: EventSelection) -> EventOutcome {
        let event = event.into_event();
        let _reactor = self.reactor.enter();
        let _host = HostScope::enter(self.host.clone());
        let Ok(mut page) = self.page.try_borrow_mut() else {
            warn!("vmux_page: an event arrived while the page was rendering");
            return EventOutcome::unreadable();
        };

        *self.selection.borrow_mut() = selection;
        let element = Element::new(event.element, self.requests.clone(), self.reads.clone());
        let outcome = page.handle(event, element);
        *self.selection.borrow_mut() = EventSelection::default();
        drop(page);
        self.waker.wake();
        self.lifecycle.update(LifecycleUpdate::UiEventHandled);

        outcome
    }

    pub(crate) fn deliver(&self, id: &str, payload: &[u8]) -> bool {
        let (listeners, host, waker, lifecycle) =
            (&self.listeners, &self.host, &self.waker, &self.lifecycle);
        SurfaceHost::deliver(listeners, self.reactor, host, waker, lifecycle, id, payload)
    }
}
