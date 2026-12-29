use std::any::Any;
use std::future::{Future, ready};
use std::mem;
use std::pin::Pin;
use std::rc::Rc;

use dioxus::core::Runtime;
use dioxus::html::ScrollBehavior;
use dioxus::prelude::try_consume_context;
use rkyv::api::high::{HighDeserializer, HighValidator};
use rkyv::bytecheck::CheckBytes;
use rkyv::rancor;
use rkyv::util::AlignedVec;

use crate::transport::event_listener::EventListenerError;

pub type BytesListener = Box<dyn FnMut(&[u8]) -> bool>;

pub type TypedListener = Box<dyn FnMut(&dyn Any) -> bool>;

pub type TextOffsetAnswer = Pin<Box<dyn Future<Output = Option<u32>>>>;

pub type DismissAnswer = Pin<Box<dyn Future<Output = bool>>>;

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
        behavior: ScrollBehavior,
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

    pub fn listen(&self, id: &str, on_bytes: BytesListener) -> Result<(), EventListenerError> {
        (self.listen)(id, on_bytes)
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
        self.0
            .navigation_revision
            .as_ref()
            .map_or(0, |handler| handler())
    }

    pub fn current() -> Option<Self> {
        if Runtime::try_current().is_some() {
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
        let _ = Self::with_current(|host| {
            if let Some(handler) = &host.effect {
                handler(effect);
            }
        });
    }

    pub(crate) fn run_script(script: String) {
        Self::emit_effect(HostEffect::RunScript { script });
    }

    pub(crate) fn focus_element(id: &str) {
        Self::emit_effect(HostEffect::Focus {
            element: id.to_string(),
        });
    }

    pub(crate) fn watch_window_dismiss() -> DismissAnswer {
        Self::with_current(|host| match &host.watch_dismiss {
            Some(handler) => handler(DismissWatch::Window),
            None => Box::pin(ready(false)),
        })
        .unwrap_or_else(|_| Box::pin(ready(false)))
    }

    pub(crate) fn watch_outside_dismiss(
        element_id: &str,
        open_attribute: Option<&str>,
    ) -> DismissAnswer {
        Self::with_current(|host| match &host.watch_dismiss {
            Some(handler) => handler(DismissWatch::Outside {
                element: element_id.to_string(),
                open_attribute: open_attribute.map(str::to_string),
            }),
            None => Box::pin(ready(false)),
        })
        .unwrap_or_else(|_| Box::pin(ready(false)))
    }

    pub(crate) fn watch_dropdown_dismiss(popup_id: &str, activation: u64) -> DismissAnswer {
        Self::with_current(|host| match &host.watch_dismiss {
            Some(handler) => handler(DismissWatch::Dropdown {
                popup: popup_id.to_string(),
                activation,
            }),
            None => Box::pin(ready(false)),
        })
        .unwrap_or_else(|_| Box::pin(ready(false)))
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
    T::Archived: rkyv::Deserialize<T, HighDeserializer<rancor::Error>>
        + for<'b> CheckBytes<HighValidator<'b, rancor::Error>>,
{
    type Error = rancor::Error;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        if (bytes.as_ptr() as usize).is_multiple_of(mem::align_of::<T::Archived>()) {
            rkyv::from_bytes::<T, rancor::Error>(bytes).map(Self)
        } else {
            let mut aligned = AlignedVec::<16>::with_capacity(bytes.len());
            aligned.extend_from_slice(bytes);
            rkyv::from_bytes::<T, rancor::Error>(&aligned).map(Self)
        }
    }
}

pub mod bin_ipc_envelope;
pub mod event_listener;
#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::pin::pin;
    use std::task::{Context, Waker};

    use dioxus::core::{ScopeId, VirtualDom};
    use dioxus::prelude::*;

    use super::*;

    fn pump(dom: &mut VirtualDom) -> String {
        for _ in 0..4 {
            let mut context = Context::from_waker(Waker::noop());
            let _ = pin!(dom.wait_for_work()).poll(&mut context);
            dom.render_immediate_to_vec();
        }
        dioxus_ssr::render(dom)
    }

    #[component]
    fn SnapshotListener() -> Element {
        let binding = crate::hooks::use_ui_state::<SnapshotState>();
        let value = binding.state.read().value;
        rsx! { span { "value={value}" } }
    }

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

        fn send_typed(&self, id: &str, value: &dyn Any) {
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

            let bytes = rkyv::to_bytes::<rancor::Error>(&Ping { value: 7 }).unwrap();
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
        let mut dom = VirtualDom::new(SnapshotListener);
        dom.provide_root_context(host.binding());
        dom.rebuild_to_vec();
        pump(&mut dom);

        let frame = vmux_api::UiStateFrame::<
            SnapshotState,
            <SnapshotState as vmux_api::UiState>::Update,
        >::Snapshot(SnapshotState { value: 7 });
        let bytes = rkyv::to_bytes::<rancor::Error>(&frame).unwrap();

        host.send(<SnapshotState as vmux_api::BinEvent>::id(), &bytes)
            .unwrap();

        assert!(pump(&mut dom).contains("value=7"));
    }

    #[test]
    fn typed_state_emit_delivers_directly_without_bytes() {
        let host = Rc::new(LoopbackHost::default());
        let mut dom = VirtualDom::new(SnapshotListener);
        dom.provide_root_context(host.binding());
        dom.rebuild_to_vec();
        pump(&mut dom);

        let frame = vmux_api::UiStateFrame::<
            SnapshotState,
            <SnapshotState as vmux_api::UiState>::Update,
        >::Snapshot(SnapshotState { value: 42 });

        host.send_typed(<SnapshotState as vmux_api::BinEvent>::id(), &frame);

        assert!(pump(&mut dom).contains("value=42"));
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
