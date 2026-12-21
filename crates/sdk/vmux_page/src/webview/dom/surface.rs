use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::OnceLock;

use vmux_api::BinEvent;
use vmux_ui::hooks::EventListenerError;
use vmux_ui::transport::{BytesListener, DismissAnswer, PageHost, TextOffsetAnswer, TypedListener};

use crate::EventRequest;
use crate::webview::dom_request::{DomRequest, RequestQueue};
use crate::webview::embed::{LifecycleSink, LifecycleUpdate, Outbox, Wake};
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
    pub(super) outbox: Rc<dyn Outbox>,
    pub(super) listeners: Listeners,
    pub(super) typed_listeners: TypedListeners,
    pub(super) requests: RequestQueue,
    pub(super) reads: PendingReads,
    pub(super) selection: Rc<RefCell<EventSelection>>,
    pub(super) lifecycle: Rc<dyn LifecycleSink>,
    pub(super) navigation_revision: Rc<Cell<u64>>,
    pub(super) ipc_epoch: Rc<Cell<u64>>,
    pub(super) blocked: Rc<Cell<bool>>,
    pub(super) ready_requested: Rc<Cell<bool>>,
    pub(super) deferred_sends: Rc<RefCell<DeferredSends>>,
    pub(super) waker: Rc<dyn Wake>,
}

impl SurfaceHost {
    pub(super) fn reactor() -> &'static tokio::runtime::Handle {
        static REACTOR: OnceLock<vmux_task::TokioRuntime> = OnceLock::new();
        &REACTOR.get_or_init(vmux_task::TokioRuntime::new).handle
    }

    pub(super) fn deliver(
        self: &Rc<Self>,
        reactor: &tokio::runtime::Handle,
        id: &str,
        payload: &[u8],
    ) -> bool {
        let host: Rc<dyn PageHost> = self.clone();
        Self::dispatch(
            &self.listeners,
            reactor,
            &host,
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
        let host: Rc<dyn PageHost> = self.clone();
        Self::dispatch(
            &self.typed_listeners,
            reactor,
            &host,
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
        host: &Rc<dyn PageHost>,
        waker: &Rc<dyn Wake>,
        lifecycle: &Rc<dyn LifecycleSink>,
        id: &str,
        mut call: impl FnMut(&mut L) -> bool,
    ) -> bool {
        let _reactor = reactor.enter();
        let _host = vmux_ui::transport::HostScope::enter(host.clone());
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
        waker.wake();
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
}

impl PageHost for SurfaceHost {
    fn navigation_revision(&self) -> u64 {
        self.navigation_revision.get()
    }

    fn send_deferred(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        if !self.blocked.get() || id == vmux_api::PageReady::id() {
            return self.send(id, bytes);
        }
        self.deferred_sends.borrow_mut().push(DeferredSend {
            id: id.to_string(),
            bytes: bytes.to_vec(),
            revision: self.navigation_revision.get(),
            epoch: self.ipc_epoch.get(),
        });
        self.waker.wake();
        Ok(())
    }

    fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        if id == vmux_api::PageReady::id() {
            tracing::info!(
                "vmux_page: page ready requested revision={} epoch={}",
                self.navigation_revision.get(),
                self.ipc_epoch.get(),
            );
            self.ready_requested.set(true);
            self.waker.wake();
            return Ok(());
        }
        if self.blocked.get() {
            return Err(EventListenerError::Unsupported);
        }
        self.outbox.send(
            id,
            bytes,
            self.navigation_revision.get(),
            self.ipc_epoch.get(),
        )
    }

    fn listen(&self, id: &str, on_bytes: BytesListener) -> Result<(), EventListenerError> {
        let mut listeners = self
            .listeners
            .try_borrow_mut()
            .map_err(|_| EventListenerError::Unsupported)?;
        listeners.entry(id.to_string()).or_default().push(on_bytes);
        self.lifecycle.update(LifecycleUpdate::ListenerRegistered);

        Ok(())
    }

    fn listen_typed(&self, id: &str, on_value: TypedListener) -> Result<bool, EventListenerError> {
        let mut listeners = self
            .typed_listeners
            .try_borrow_mut()
            .map_err(|_| EventListenerError::Unsupported)?;
        listeners.entry(id.to_string()).or_default().push(on_value);
        Ok(true)
    }

    fn focus_element(&self, element_id: &str) {
        self.request(DomRequest::Focus {
            element: element_id.to_string(),
        });
    }

    fn show_element_popover(&self, element_id: &str) {
        self.request(DomRequest::ShowPopover {
            element: element_id.to_string(),
        });
    }

    fn show_dropdown_popover(&self, element_id: &str) {
        self.lifecycle.update(LifecycleUpdate::DropdownOpened);
        self.show_element_popover(element_id);
    }

    fn scroll_element_into_view(&self, element_id: &str) {
        self.request(DomRequest::ScrollIntoView {
            element: element_id.to_string(),
        });
    }

    fn scroll_element_into_view_vertical(&self, element_id: &str) {
        self.request(DomRequest::ScrollIntoViewVertical {
            element: element_id.to_string(),
        });
    }

    fn scroll_element_to(&self, element_id: &str, top: f64) {
        self.request(DomRequest::ScrollTo {
            element: element_id.to_string(),
            top,
            behavior: "instant",
        });
    }

    fn scroll_element_to_smooth(&self, element_id: &str, top: f64) {
        self.request(DomRequest::ScrollTo {
            element: element_id.to_string(),
            top,
            behavior: "smooth",
        });
    }

    fn animate_height(&self, element_id: &str, duration_ms: u32) {
        let duration_ms = vmux_ui::motion::Motion::bounded(duration_ms);
        self.request(DomRequest::AnimateHeight {
            element: element_id.to_string(),
            duration_ms,
        });
    }

    fn animate_layout(&self, element_id: &str, duration_ms: u32) {
        let duration_ms = vmux_ui::motion::Motion::bounded(duration_ms);
        self.request(DomRequest::AnimateLayout {
            element: element_id.to_string(),
            duration_ms,
        });
    }

    fn preserve_scroll(&self) {
        self.request(DomRequest::PreserveScroll);
    }

    fn reveal_first_rendered(&self, element_ids: &[&str], centered: bool) {
        self.request(DomRequest::RevealElement {
            elements: element_ids.iter().map(|id| id.to_string()).collect(),
            block: if centered { "center" } else { "nearest" },
        });
    }

    fn text_offset_at(&self, element_id: &str, x: f64, y: f64) -> TextOffsetAnswer {
        let measurement = self.reads.ask();
        self.request(DomRequest::TextOffsetAtPoint {
            element: element_id.to_string(),
            token: measurement.token(),
            x,
            y,
        });

        Box::pin(async move {
            let [offset, _, _, _] = measurement.await.ok()?;

            Some(offset.max(0.0) as u32)
        })
    }

    fn section_at_top(&self, container: &str) -> TextOffsetAnswer {
        let measurement = self.reads.ask();
        self.request(DomRequest::SectionAtTop {
            element: container.to_string(),
            token: measurement.token(),
        });
        Box::pin(async move {
            let [section, _, _, _] = measurement.await.ok()?;
            Some(section.max(0.0) as u32)
        })
    }

    fn scroll_section(
        &self,
        container: &str,
        element: &str,
        behavior: dioxus_html::ScrollBehavior,
    ) {
        self.request(DomRequest::ScrollSection {
            container: container.to_string(),
            element: element.to_string(),
            behavior: if behavior == dioxus_html::ScrollBehavior::Smooth {
                "smooth"
            } else {
                "instant"
            },
        });
    }

    fn select_element_text(&self, element_id: &str) {
        self.request(DomRequest::SelectAll {
            element: element_id.to_string(),
        });
    }

    fn toggle_media(&self, element_id: &str) {
        self.request(DomRequest::ToggleMedia {
            element: element_id.to_string(),
        });
    }

    fn offer_element_text(&self, element_id: &str) {
        self.request(DomRequest::OfferText {
            element: element_id.to_string(),
        });
    }

    fn write_to_clipboard(&self, text: &str) {
        #[cfg(feature = "host")]
        vmux_ecs::clipboard::Clipboard::write(text.to_string());
        #[cfg(not(feature = "host"))]
        let _ = text;
    }

    fn event_field_selection(&self, element_id: &str) -> (usize, usize) {
        self.selection.borrow().in_field(element_id)
    }

    fn event_document_has_selection(&self) -> bool {
        self.selection.borrow().in_document()
    }

    fn resolves_keys(&self) -> bool {
        true
    }

    fn place_caret(&self, element_id: &str, byte: usize) {
        self.request(DomRequest::PlaceCaret {
            element: element_id.to_string(),
            byte,
        });
    }

    fn caret_to_end(&self, element_id: &str) {
        self.request(DomRequest::CaretToEnd {
            element: element_id.to_string(),
        });
    }

    fn run_script(&self, script: String) {
        self.request(DomRequest::RunScript { script });
    }

    fn watch_window_dismiss(&self) -> DismissAnswer {
        let measurement = self.reads.ask_watch();
        self.request(DomRequest::WatchWindowDismiss {
            token: measurement.token(),
        });
        WatchCancelGuard::wait(measurement, self.requests.clone())
    }

    fn watch_outside_dismiss(
        &self,
        element_id: &str,
        open_attribute: Option<&str>,
    ) -> DismissAnswer {
        let measurement = self.reads.ask_watch();
        self.request(DomRequest::WatchOutsideDismiss {
            token: measurement.token(),
            element: element_id.to_string(),
            open_attribute: open_attribute.map(str::to_string),
        });
        WatchCancelGuard::wait(measurement, self.requests.clone())
    }

    fn watch_dropdown_dismiss(&self, popup_id: &str, activation: u64) -> DismissAnswer {
        let measurement = self.reads.ask_watch();
        self.request(DomRequest::WatchDropdownDismiss {
            token: measurement.token(),
            element: popup_id.to_string(),
            activation,
        });
        WatchCancelGuard::wait(measurement, self.requests.clone())
    }
}

struct WatchCancelGuard {
    token: u64,
    requests: RequestQueue,
    completed: bool,
}

impl WatchCancelGuard {
    fn wait(measurement: Measurement, requests: RequestQueue) -> DismissAnswer {
        let guard = Self {
            token: measurement.token(),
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

impl Drop for WatchCancelGuard {
    fn drop(&mut self) {
        if !self.completed {
            self.requests
                .push(DomRequest::CancelWatch { token: self.token });
        }
    }
}
