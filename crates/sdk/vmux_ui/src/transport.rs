use dioxus::prelude::try_consume_context;
use std::rc::Rc;

use crate::transport::event_listener::EventListenerError;

pub type BytesListener = Box<dyn FnMut(&[u8]) -> bool>;

pub type TypedListener = Box<dyn FnMut(&dyn std::any::Any) -> bool>;

pub type TextOffsetAnswer = std::pin::Pin<Box<dyn std::future::Future<Output = Option<u32>>>>;

pub type DismissAnswer = std::pin::Pin<Box<dyn std::future::Future<Output = bool>>>;

pub type SendHandler = Box<dyn Fn(&str, &[u8]) -> Result<(), EventListenerError>>;

pub type ListenHandler = Box<dyn Fn(&str, BytesListener) -> Result<(), EventListenerError>>;

pub type ListenTypedHandler = Box<dyn Fn(&str, TypedListener) -> Result<bool, EventListenerError>>;

pub type EffectHandler = Box<dyn Fn(HostEffect)>;

pub type MeasureHandler = Box<dyn Fn(HostMeasurement) -> TextOffsetAnswer>;

pub type DismissHandler = Box<dyn Fn(DismissWatch) -> DismissAnswer>;

pub type RevisionHandler = Box<dyn Fn() -> u64>;

pub type FieldSelectionHandler = Box<dyn Fn(&str) -> (usize, usize)>;

pub type DocumentSelectionHandler = Box<dyn Fn() -> bool>;

pub enum HostEffect {
    Focus {
        element: String,
    },
    ShowPopover {
        element: String,
    },
    ShowDropdownPopover {
        element: String,
    },
    ScrollIntoView {
        element: String,
    },
    ScrollIntoViewVertical {
        element: String,
    },
    RevealFirstRendered {
        elements: Vec<String>,
        centered: bool,
    },
    ScrollTo {
        element: String,
        top: f64,
    },
    ScrollToSmooth {
        element: String,
        top: f64,
    },
    ScrollSection {
        container: String,
        element: String,
        behavior: dioxus::html::ScrollBehavior,
    },
    AnimateHeight {
        element: String,
        duration_ms: u32,
    },
    AnimateLayout {
        element: String,
        duration_ms: u32,
    },
    PreserveScroll,
    SelectText {
        element: String,
    },
    ToggleMedia {
        element: String,
    },
    OfferText {
        element: String,
    },
    PlaceCaret {
        element: String,
        byte: usize,
    },
    CaretToEnd {
        element: String,
    },
    RunScript {
        script: String,
    },
    WriteClipboard {
        text: String,
    },
}

pub enum HostMeasurement {
    SectionAtTop { container: String },
    TextOffsetAt { element: String, x: f64, y: f64 },
}

pub enum DismissWatch {
    Window,
    Outside {
        element: String,
        open_attribute: Option<String>,
    },
    Dropdown {
        popup: String,
        activation: u64,
    },
}

pub struct PageHost {
    pub send: SendHandler,
    pub send_deferred: Option<SendHandler>,
    pub listen: ListenHandler,
    pub listen_typed: Option<ListenTypedHandler>,
    pub effect: Option<EffectHandler>,
    pub measure: Option<MeasureHandler>,
    pub watch_dismiss: Option<DismissHandler>,
    pub navigation_revision: Option<RevisionHandler>,
    pub field_selection: Option<FieldSelectionHandler>,
    pub document_has_selection: Option<DocumentSelectionHandler>,
    pub resolves_keys: bool,
}

impl Default for PageHost {
    fn default() -> Self {
        Self {
            send: Box::new(|_, _| Ok(())),
            send_deferred: None,
            listen: Box::new(|_, _| Ok(())),
            listen_typed: None,
            effect: None,
            measure: None,
            watch_dismiss: None,
            navigation_revision: None,
            field_selection: None,
            document_has_selection: None,
            resolves_keys: false,
        }
    }
}

impl PageHost {
    pub fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        (self.send)(id, bytes)
    }

    pub fn send_deferred(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        match &self.send_deferred {
            Some(handler) => handler(id, bytes),
            None => (self.send)(id, bytes),
        }
    }

    pub fn navigation_revision(&self) -> u64 {
        self.navigation_revision
            .as_ref()
            .map_or(0, |handler| handler())
    }

    pub fn listen(&self, id: &str, on_bytes: BytesListener) -> Result<(), EventListenerError> {
        (self.listen)(id, on_bytes)
    }

    pub fn listen_typed(
        &self,
        id: &str,
        on_value: TypedListener,
    ) -> Result<bool, EventListenerError> {
        match &self.listen_typed {
            Some(handler) => handler(id, on_value),
            None => Ok(false),
        }
    }

    pub fn effect(&self, effect: HostEffect) {
        if let Some(handler) = &self.effect {
            handler(effect);
        }
    }

    pub fn measure(&self, query: HostMeasurement) -> TextOffsetAnswer {
        match &self.measure {
            Some(handler) => handler(query),
            None => Box::pin(std::future::ready(None)),
        }
    }

    pub fn watch_dismiss(&self, watch: DismissWatch) -> DismissAnswer {
        match &self.watch_dismiss {
            Some(handler) => handler(watch),
            None => Box::pin(std::future::ready(false)),
        }
    }

    pub fn event_field_selection(&self, element_id: &str) -> (usize, usize) {
        self.field_selection
            .as_ref()
            .map_or((0, 0), |handler| handler(element_id))
    }

    pub fn event_document_has_selection(&self) -> bool {
        self.document_has_selection
            .as_ref()
            .is_some_and(|handler| handler())
    }

    pub fn resolves_keys(&self) -> bool {
        self.resolves_keys
    }

    pub(crate) fn listen_state<T, F>(&self, on_event: F) -> Result<(), EventListenerError>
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
        let typed = Rc::clone(&on_event);
        let _ = self.listen_typed(
            T::id(),
            Box::new(move |value| {
                value
                    .downcast_ref::<vmux_api::UiStateFrame<T, T::Update>>()
                    .and_then(|msg| typed.try_borrow_mut().ok().map(|mut f| f(msg.clone())))
                    .unwrap_or(true)
            }),
        )?;
        self.listen(
            T::id(),
            Box::new(move |bytes| {
                HostPayload::try_from(bytes)
                    .ok()
                    .and_then(|HostPayload(msg)| on_event.try_borrow_mut().ok().map(|mut f| f(msg)))
                    .unwrap_or(true)
            }),
        )
    }
}

#[derive(Clone)]
pub struct HostBinding(pub Rc<PageHost>);

impl HostBinding {
    pub fn new(host: PageHost) -> Self {
        Self(Rc::new(host))
    }

    pub fn noop() -> Self {
        Self::new(PageHost::default())
    }

    pub fn navigation_revision(&self) -> u64 {
        self.0.navigation_revision()
    }

    pub fn current() -> Option<Self> {
        if dioxus::core::Runtime::try_current().is_some() {
            return try_consume_context::<Self>();
        }
        None
    }

    pub(crate) fn with_current<R>(f: impl FnOnce(&PageHost) -> R) -> Result<R, EventListenerError> {
        Self::current()
            .map(|binding| f(binding.0.as_ref()))
            .ok_or(EventListenerError::NoHost)
    }

    pub(crate) fn emit_effect(effect: HostEffect) {
        let _ = Self::with_current(|host| host.effect(effect));
    }

    pub(crate) fn run_script(script: String) {
        Self::emit_effect(HostEffect::RunScript { script });
    }

    pub(crate) fn focus_element(id: &str) {
        Self::emit_effect(HostEffect::Focus {
            element: id.to_string(),
        });
    }

    pub(crate) fn watch_dismiss(watch: DismissWatch) -> DismissAnswer {
        Self::with_current(|host| host.watch_dismiss(watch))
            .unwrap_or_else(|_| Box::pin(std::future::ready(false)))
    }

    pub(crate) fn watch_window_dismiss() -> DismissAnswer {
        Self::watch_dismiss(DismissWatch::Window)
    }

    pub(crate) fn watch_outside_dismiss(
        element_id: &str,
        open_attribute: Option<&str>,
    ) -> DismissAnswer {
        Self::watch_dismiss(DismissWatch::Outside {
            element: element_id.to_string(),
            open_attribute: open_attribute.map(str::to_string),
        })
    }

    pub(crate) fn watch_dropdown_dismiss(popup_id: &str, activation: u64) -> DismissAnswer {
        Self::watch_dismiss(DismissWatch::Dropdown {
            popup: popup_id.to_string(),
            activation,
        })
    }

    pub(crate) fn show_element_popover(element_id: &str) {
        Self::emit_effect(HostEffect::ShowPopover {
            element: element_id.to_string(),
        });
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

    fn with_host<R>(host: HostBinding, run: impl FnOnce() -> R) -> R {
        let dom = VirtualDom::new(VNode::empty);
        dom.provide_root_context(host);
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
        fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
            self.listeners
                .borrow_mut()
                .retain_mut(|(registered, on_bytes)| registered != id || on_bytes(bytes));
            Ok(())
        }

        fn send_typed(&self, id: &str, value: &dyn std::any::Any) {
            self.typed_listeners
                .borrow_mut()
                .retain_mut(|(registered, on_value)| registered != id || on_value(value));
        }

        fn binding(self: &Rc<Self>) -> HostBinding {
            let send_host = Rc::clone(self);
            let listen_host = Rc::clone(self);
            let typed_host = Rc::clone(self);
            HostBinding::new(PageHost {
                send: Box::new(move |id, bytes| send_host.send(id, bytes)),
                listen: Box::new(move |id, on_bytes| {
                    listen_host
                        .listeners
                        .borrow_mut()
                        .push((id.to_string(), on_bytes));
                    Ok(())
                }),
                listen_typed: Some(Box::new(move |id, on_value| {
                    typed_host
                        .typed_listeners
                        .borrow_mut()
                        .push((id.to_string(), on_value));
                    Ok(true)
                })),
                ..PageHost::default()
            })
        }
    }

    #[test]
    fn a_payload_reaches_the_listener_registered_for_its_id() {
        let host = Rc::new(LoopbackHost::default());
        with_host(host.binding(), || {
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
        with_host(host.binding(), || {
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
        with_host(host.binding(), || {
            HostBinding::with_current(|host| {
                host.listen_state::<SnapshotState, _>(move |frame| {
                    sink.borrow_mut().push(frame);
                    true
                })
            })
            .unwrap()
            .unwrap();
        });
        let frame = vmux_api::UiStateFrame::<
            SnapshotState,
            <SnapshotState as vmux_api::UiState>::Update,
        >::Snapshot(SnapshotState { value: 7 });
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&frame).unwrap();

        host.send(<SnapshotState as vmux_api::BinEvent>::id(), &bytes)
            .unwrap();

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
        with_host(host.binding(), || {
            HostBinding::with_current(|host| {
                host.listen_state::<SnapshotState, _>(move |frame| {
                    sink.borrow_mut().push(frame);
                    true
                })
            })
            .unwrap()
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

    impl CountingHost {
        fn binding(self: &Rc<Self>) -> HostBinding {
            let host = Rc::clone(self);
            HostBinding::new(PageHost {
                send: Box::new(move |_id, _bytes| {
                    *host.sent.borrow_mut() += 1;
                    Ok(())
                }),
                ..PageHost::default()
            })
        }
    }

    #[test]
    fn a_page_addresses_its_own_host_even_while_another_is_mounted() {
        let first = Rc::new(CountingHost::default());
        let second = Rc::new(CountingHost::default());

        with_host(first.binding(), || {
            HostBinding::with_current(|host| host.send("a", &[]))
                .unwrap()
                .unwrap();
            with_host(second.binding(), || {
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
