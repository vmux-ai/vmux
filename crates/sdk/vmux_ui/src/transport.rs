use std::rc::Rc;

use crate::transport::event_listener::EventListenerError;

pub trait PageHost {
    fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError>;

    fn send_deferred(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        self.send(id, bytes)
    }

    fn navigation_revision(&self) -> u64 {
        0
    }

    fn listen(&self, id: &str, on_bytes: BytesListener) -> Result<(), EventListenerError>;

    fn listen_typed(
        &self,
        _id: &str,
        _on_value: TypedListener,
    ) -> Result<bool, EventListenerError> {
        Ok(false)
    }

    fn focus_element(&self, _element_id: &str) {}

    fn show_element_popover(&self, _element_id: &str) {}

    fn show_dropdown_popover(&self, element_id: &str) {
        self.show_element_popover(element_id);
    }

    fn scroll_element_into_view(&self, _element_id: &str) {}

    fn scroll_element_into_view_vertical(&self, _element_id: &str) {}

    fn reveal_first_rendered(&self, _element_ids: &[&str], _centered: bool) {}

    fn scroll_element_to(&self, _element_id: &str, _top: f64) {}

    fn scroll_element_to_smooth(&self, element_id: &str, top: f64) {
        self.scroll_element_to(element_id, top);
    }

    fn section_at_top(&self, _container: &str) -> TextOffsetAnswer {
        Box::pin(std::future::ready(None))
    }

    fn scroll_section(
        &self,
        _container: &str,
        _element: &str,
        _behavior: dioxus::html::ScrollBehavior,
    ) {
    }

    fn animate_height(&self, _element_id: &str, _duration_ms: u32) {}
    fn animate_layout(&self, _element_id: &str, _duration_ms: u32) {}

    fn preserve_scroll(&self) {}

    fn text_offset_at(&self, _element_id: &str, _x: f64, _y: f64) -> TextOffsetAnswer {
        Box::pin(std::future::ready(None))
    }

    fn select_element_text(&self, _element_id: &str) {}

    fn toggle_media(&self, _element_id: &str) {}

    fn offer_element_text(&self, _element_id: &str) {}

    fn place_caret(&self, _element_id: &str, _byte: usize) {}

    fn caret_to_end(&self, _element_id: &str) {}

    fn run_script(&self, _script: String) {}

    fn event_field_selection(&self, _element_id: &str) -> (usize, usize) {
        (0, 0)
    }

    fn event_document_has_selection(&self) -> bool {
        false
    }

    fn write_to_clipboard(&self, _text: &str) {}

    fn resolves_keys(&self) -> bool {
        false
    }

    fn watch_window_dismiss(&self) -> DismissAnswer {
        Box::pin(std::future::ready(false))
    }

    fn watch_outside_dismiss(
        &self,
        _element_id: &str,
        _open_attribute: Option<&str>,
    ) -> DismissAnswer {
        Box::pin(std::future::ready(false))
    }

    fn watch_dropdown_dismiss(&self, _popup_id: &str, _activation: u64) -> DismissAnswer {
        Box::pin(std::future::ready(false))
    }
}

pub type BytesListener = Box<dyn FnMut(&[u8]) -> bool>;

pub type TypedListener = Box<dyn FnMut(&dyn std::any::Any) -> bool>;

pub type TextOffsetAnswer = std::pin::Pin<Box<dyn std::future::Future<Output = Option<u32>>>>;

pub type DismissAnswer = std::pin::Pin<Box<dyn std::future::Future<Output = bool>>>;

#[derive(Clone)]
pub struct HostBinding(pub Rc<dyn PageHost>);

impl HostBinding {
    pub fn navigation_revision(&self) -> u64 {
        self.0.navigation_revision()
    }

    pub fn current() -> Option<Self> {
        if dioxus::core::Runtime::try_current().is_some() {
            return dioxus::prelude::try_consume_context::<Self>();
        }
        None
    }

    pub(crate) fn with_current<R>(
        f: impl FnOnce(&dyn PageHost) -> R,
    ) -> Result<R, EventListenerError> {
        Self::current()
            .map(|binding| f(binding.0.as_ref()))
            .ok_or(EventListenerError::NoHost)
    }

    pub(crate) fn run_script(script: String) {
        let _ = Self::with_current(|host| host.run_script(script));
    }

    pub(crate) fn focus_element(id: &str) {
        let _ = Self::with_current(|host| host.focus_element(id));
    }

    pub(crate) fn watch_window_dismiss() -> DismissAnswer {
        Self::with_current(|host| host.watch_window_dismiss())
            .unwrap_or_else(|_| Box::pin(std::future::ready(false)))
    }

    pub(crate) fn watch_outside_dismiss(
        element_id: &str,
        open_attribute: Option<&str>,
    ) -> DismissAnswer {
        Self::with_current(|host| host.watch_outside_dismiss(element_id, open_attribute))
            .unwrap_or_else(|_| Box::pin(std::future::ready(false)))
    }

    pub(crate) fn watch_dropdown_dismiss(popup_id: &str, activation: u64) -> DismissAnswer {
        Self::with_current(|host| host.watch_dropdown_dismiss(popup_id, activation))
            .unwrap_or_else(|_| Box::pin(std::future::ready(false)))
    }

    pub(crate) fn show_element_popover(element_id: &str) {
        let _ = Self::with_current(|host| host.show_element_popover(element_id));
    }

    pub(crate) fn listen_state<T, F>(on_event: F) -> Result<(), EventListenerError>
    where
        T: vmux_api::UiState + rkyv::Archive + 'static,
        T::Archived: rkyv::Deserialize<T, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
            + for<'a> rkyv::bytecheck::CheckBytes<
                rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>,
            >,
        vmux_api::UiStateFrame<T, T::Update>: rkyv::Archive + Clone + 'static,
        <vmux_api::UiStateFrame<T, T::Update> as rkyv::Archive>::Archived:
            rkyv::Deserialize<
                    vmux_api::UiStateFrame<T, T::Update>,
                    rkyv::api::high::HighDeserializer<rkyv::rancor::Error>,
                > + for<'a> rkyv::bytecheck::CheckBytes<
                    rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>,
                >,
        F: FnMut(vmux_api::UiStateFrame<T, T::Update>) -> bool + 'static,
    {
        let on_event = Rc::new(std::cell::RefCell::new(on_event));
        let typed_handler = Rc::clone(&on_event);
        let _ = Self::with_current(|host| {
            host.listen_typed(
                T::id(),
                Box::new(move |value| {
                    if let Some(msg) = value.downcast_ref::<vmux_api::UiStateFrame<T, T::Update>>()
                    {
                        let Ok(mut handler) = typed_handler.try_borrow_mut() else {
                            return true;
                        };
                        return handler(msg.clone());
                    }
                    true
                }),
            )
        })??;
        Self::with_current(|host| {
            host.listen(
                T::id(),
                Box::new(move |bytes| {
                    if let Ok(HostPayload(msg)) = HostPayload::try_from(bytes)
                        && let Ok(mut handler) = on_event.try_borrow_mut()
                    {
                        return handler(msg);
                    }
                    true
                }),
            )
        })?
    }
}

impl PartialEq for HostBinding {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

pub struct HostPayload<T>(pub T);

impl<T> TryFrom<&[u8]> for HostPayload<T>
where
    T: rkyv::Archive,
    T::Archived: rkyv::Deserialize<T, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
        + for<'b> rkyv::bytecheck::CheckBytes<rkyv::api::high::HighValidator<'b, rkyv::rancor::Error>>,
{
    type Error = rkyv::rancor::Error;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        if (bytes.as_ptr() as usize).is_multiple_of(std::mem::align_of::<T::Archived>()) {
            rkyv::from_bytes::<T, rkyv::rancor::Error>(bytes).map(Self)
        } else {
            let mut aligned = rkyv::util::AlignedVec::<16>::with_capacity(bytes.len());
            aligned.extend_from_slice(bytes);
            rkyv::from_bytes::<T, rkyv::rancor::Error>(&aligned).map(Self)
        }
    }
}

pub mod bin_ipc_envelope;
pub mod event_listener;
#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use dioxus::core::{ScopeId, VirtualDom};
    use dioxus::prelude::VNode;

    use super::*;

    fn with_host<R>(host: Rc<dyn PageHost>, run: impl FnOnce() -> R) -> R {
        let dom = VirtualDom::new(VNode::empty);
        dom.provide_root_context(HostBinding(host));
        dom.runtime().in_scope(ScopeId::ROOT, run)
    }

    #[derive(Debug, PartialEq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
    struct Ping {
        value: u32,
    }

    #[vmux_api::ui_state(Default, Eq)]
    struct SnapshotState {
        value: u32,
    }

    #[derive(Default)]
    struct LoopbackHost {
        listeners: RefCell<Vec<(String, BytesListener)>>,
        typed_listeners: RefCell<Vec<(String, TypedListener)>>,
    }

    impl LoopbackHost {
        fn send_typed(&self, id: &str, value: &dyn std::any::Any) {
            self.typed_listeners
                .borrow_mut()
                .retain_mut(|(registered, on_value)| registered != id || on_value(value));
        }
    }

    impl PageHost for LoopbackHost {
        fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
            self.listeners
                .borrow_mut()
                .retain_mut(|(registered, on_bytes)| registered != id || on_bytes(bytes));
            Ok(())
        }

        fn listen(&self, id: &str, on_bytes: BytesListener) -> Result<(), EventListenerError> {
            self.listeners.borrow_mut().push((id.to_string(), on_bytes));
            Ok(())
        }

        fn listen_typed(
            &self,
            id: &str,
            on_value: TypedListener,
        ) -> Result<bool, EventListenerError> {
            self.typed_listeners
                .borrow_mut()
                .push((id.to_string(), on_value));
            Ok(true)
        }
    }

    #[test]
    fn a_payload_reaches_the_listener_registered_for_its_id() {
        with_host(Rc::new(LoopbackHost::default()), || {
            let seen = Rc::new(RefCell::new(Vec::<Ping>::new()));
            let sink = seen.clone();
            HostBinding::with_current(|host| {
                host.listen(
                    "ping",
                    Box::new(move |bytes| {
                        if let Ok(HostPayload(ping)) = HostPayload::<Ping>::try_from(bytes) {
                            sink.borrow_mut().push(ping);
                        }
                        true
                    }),
                )
            })
            .unwrap()
            .unwrap();

            let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&Ping { value: 7 }).unwrap();
            HostBinding::with_current(|host| host.send("ping", &bytes))
                .unwrap()
                .unwrap();
            HostBinding::with_current(|host| host.send("other", &bytes))
                .unwrap()
                .unwrap();

            assert_eq!(*seen.borrow(), vec![Ping { value: 7 }]);
        });
    }

    #[test]
    fn an_inactive_listener_is_removed_after_delivery() {
        let host = Rc::new(LoopbackHost::default());
        with_host(host.clone(), || {
            HostBinding::with_current(|host| host.listen("once", Box::new(|_| false)))
                .unwrap()
                .unwrap();

            HostBinding::with_current(|host| host.send("once", &[]))
                .unwrap()
                .unwrap();
            HostBinding::with_current(|host| host.send("once", &[]))
                .unwrap()
                .unwrap();
        });

        assert!(host.listeners.borrow().is_empty());
    }

    #[test]
    fn mobile_state_emit_reaches_the_shared_state_listener() {
        let host = Rc::new(LoopbackHost::default());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        with_host(host.clone(), || {
            HostBinding::listen_state::<SnapshotState, _>(move |frame| {
                sink.borrow_mut().push(frame);
                true
            })
            .unwrap();
        });
        let emit = vmux_api::page::UiStateEmit::from_state(&SnapshotState { value: 7 }).unwrap();

        host.send(&emit.id, &emit.bytes).unwrap();

        assert_eq!(
            *seen.borrow(),
            vec![vmux_api::UiStateFrame::Snapshot(SnapshotState { value: 7 })]
        );
    }

    #[test]
    fn typed_state_emit_delivers_directly_without_bytes() {
        let host = Rc::new(LoopbackHost::default());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        with_host(host.clone(), || {
            HostBinding::listen_state::<SnapshotState, _>(move |frame| {
                sink.borrow_mut().push(frame);
                true
            })
            .unwrap();
        });
        let frame = vmux_api::UiStateFrame::<
            SnapshotState,
            <SnapshotState as vmux_api::UiState>::Update,
        >::Snapshot(SnapshotState { value: 42 });

        host.send_typed(<SnapshotState as vmux_api::BinEvent>::id(), &frame);

        assert_eq!(*seen.borrow(), vec![frame]);
    }

    #[derive(Default)]
    struct CountingHost {
        sent: RefCell<usize>,
    }

    impl PageHost for CountingHost {
        fn send(&self, _id: &str, _bytes: &[u8]) -> Result<(), EventListenerError> {
            *self.sent.borrow_mut() += 1;
            Ok(())
        }

        fn listen(&self, _id: &str, _on_bytes: BytesListener) -> Result<(), EventListenerError> {
            Ok(())
        }
    }

    #[test]
    fn a_page_addresses_its_own_host_even_while_another_is_mounted() {
        let first = Rc::new(CountingHost::default());
        let second = Rc::new(CountingHost::default());

        with_host(first.clone(), || {
            HostBinding::with_current(|host| host.send("a", &[]))
                .unwrap()
                .unwrap();
            with_host(second.clone(), || {
                HostBinding::with_current(|host| host.send("b", &[]))
                    .unwrap()
                    .unwrap();
                HostBinding::with_current(|host| host.send("c", &[]))
                    .unwrap()
                    .unwrap();
            });
            HostBinding::with_current(|host| host.send("d", &[]))
                .unwrap()
                .unwrap();
        });

        assert_eq!(*first.sent.borrow(), 2, "the outer page sent 'a' and 'd'");
        assert_eq!(*second.sent.borrow(), 2, "the inner page sent 'b' and 'c'");
        assert!(
            matches!(
                HostBinding::with_current(|host| host.send("e", &[])),
                Err(EventListenerError::NoHost)
            ),
            "outside any runtime context leaves no host installed"
        );
    }
}
