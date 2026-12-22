use std::cell::RefCell;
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

pub struct HostScope {
    _guard: HostScopeGuard,
}

struct HostScopeGuard(Option<Rc<dyn PageHost>>);

impl Drop for HostScopeGuard {
    fn drop(&mut self) {
        HostBinding::with_slot(|slot| *slot = self.0.take());
    }
}

#[derive(Clone)]
pub struct HostBinding(pub Rc<dyn PageHost>);

impl HostBinding {
    fn with_slot<R>(f: impl FnOnce(&mut Option<Rc<dyn PageHost>>) -> R) -> R {
        thread_local! {
            static HOST: RefCell<Option<Rc<dyn PageHost>>> = const { RefCell::new(None) };
        }
        HOST.with(|slot| f(&mut slot.borrow_mut()))
    }

    pub fn navigation_revision(&self) -> u64 {
        self.0.navigation_revision()
    }

    pub fn current() -> Option<Self> {
        if dioxus::core::Runtime::try_current().is_some()
            && let Some(binding) = dioxus::prelude::try_consume_context::<Self>()
        {
            return Some(binding);
        }
        HostScope::binding()
    }

    pub(crate) fn watch_window_dismiss() -> DismissAnswer {
        Self::current()
            .map(|binding| binding.0.watch_window_dismiss())
            .unwrap_or_else(|| Box::pin(std::future::ready(false)))
    }

    pub(crate) fn watch_outside_dismiss(
        element_id: &str,
        open_attribute: Option<&str>,
    ) -> DismissAnswer {
        Self::current()
            .map(|binding| binding.0.watch_outside_dismiss(element_id, open_attribute))
            .unwrap_or_else(|| Box::pin(std::future::ready(false)))
    }

    pub(crate) fn watch_dropdown_dismiss(popup_id: &str, activation: u64) -> DismissAnswer {
        Self::current()
            .map(|binding| binding.0.watch_dropdown_dismiss(popup_id, activation))
            .unwrap_or_else(|| Box::pin(std::future::ready(false)))
    }

    pub(crate) fn show_element_popover(element_id: &str) {
        if let Some(binding) = Self::current() {
            binding.0.show_element_popover(element_id);
        }
    }
}

impl PartialEq for HostBinding {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl HostScope {
    pub fn binding() -> Option<HostBinding> {
        HostBinding::with_slot(|slot| slot.clone().map(HostBinding))
    }

    pub fn enter(host: Rc<dyn PageHost>) -> Self {
        Self {
            _guard: HostScopeGuard(HostBinding::with_slot(|slot| slot.replace(host))),
        }
    }
}

pub(crate) struct Host;

impl Host {
    pub(crate) fn section_at_top(container: &str) -> TextOffsetAnswer {
        Self::with_installed(|host| host.section_at_top(container))
            .unwrap_or_else(|_| Box::pin(std::future::ready(None)))
    }

    pub(crate) fn scroll_section(
        container: &str,
        element: &str,
        behavior: dioxus::html::ScrollBehavior,
    ) {
        let _ = Self::with_installed(|host| host.scroll_section(container, element, behavior));
    }

    pub(crate) fn emit(id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        Self::with_installed(|host| host.send(id, bytes))?
    }

    pub(crate) fn emit_deferred(id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        Self::with_installed(|host| host.send_deferred(id, bytes))?
    }

    pub(crate) fn listen(id: &str, on_bytes: BytesListener) -> Result<(), EventListenerError> {
        Self::with_installed(|host| host.listen(id, on_bytes))?
    }

    pub(crate) fn focus_element(id: &str) {
        let _ = Self::with_installed(|host| host.focus_element(id));
    }

    pub(crate) fn show_dropdown_popover(id: &str) {
        let _ = Self::with_installed(|host| host.show_dropdown_popover(id));
    }

    pub(crate) fn select_element_text(id: &str) {
        let _ = Self::with_installed(|host| host.select_element_text(id));
    }

    pub(crate) fn offer_element_text(id: &str) {
        let _ = Self::with_installed(|host| host.offer_element_text(id));
    }

    pub(crate) fn write_to_clipboard(text: &str) {
        let _ = Self::with_installed(|host| host.write_to_clipboard(text));
    }

    pub(crate) fn event_field_selection(id: &str) -> (usize, usize) {
        Self::with_installed(|host| host.event_field_selection(id)).unwrap_or((0, 0))
    }

    pub(crate) fn event_document_has_selection() -> bool {
        Self::with_installed(|host| host.event_document_has_selection()).unwrap_or(false)
    }

    pub(crate) fn resolves_keys() -> bool {
        Self::with_installed(|host| host.resolves_keys()).unwrap_or(false)
    }

    pub(crate) fn place_caret(id: &str, byte: usize) {
        let _ = Self::with_installed(|host| host.place_caret(id, byte));
    }

    pub(crate) fn caret_to_end(id: &str) {
        let _ = Self::with_installed(|host| host.caret_to_end(id));
    }

    pub(crate) fn run_script(script: String) {
        let _ = Self::with_installed(|host| host.run_script(script));
    }

    pub(crate) fn toggle_media(id: &str) {
        let _ = Self::with_installed(|host| host.toggle_media(id));
    }

    pub(crate) fn scroll_element_to(element_id: &str, top: f64) {
        let _ = Self::with_installed(|host| host.scroll_element_to(element_id, top));
    }

    pub(crate) fn scroll_element_to_smooth(element_id: &str, top: f64) {
        let _ = Self::with_installed(|host| host.scroll_element_to_smooth(element_id, top));
    }

    pub(crate) fn animate_height(element_id: &str, duration_ms: u32) {
        let duration_ms = crate::motion::Motion::bounded(duration_ms);
        let _ = Self::with_installed(|host| host.animate_height(element_id, duration_ms));
    }

    pub(crate) fn animate_layout(element_id: &str, duration_ms: u32) {
        let duration_ms = crate::motion::Motion::bounded(duration_ms);
        let _ = Self::with_installed(|host| host.animate_layout(element_id, duration_ms));
    }

    pub(crate) fn preserve_scroll() {
        let _ = Self::with_installed(|host| host.preserve_scroll());
    }

    pub(crate) fn reveal_first_rendered(element_ids: &[&str], centered: bool) {
        let _ = Self::with_installed(|host| host.reveal_first_rendered(element_ids, centered));
    }

    pub(crate) fn text_offset_at(id: &str, x: f64, y: f64) -> TextOffsetAnswer {
        match Self::with_installed(|host| host.text_offset_at(id, x, y)) {
            Ok(answer) => answer,
            Err(_) => Box::pin(std::future::ready(None)),
        }
    }

    pub(crate) fn apply_locale(locale: &crate::i18n::Locale) {
        locale.make_current();
        let direction = match locale.direction() {
            unic_langid::CharacterDirection::RTL => "rtl",
            unic_langid::CharacterDirection::LTR => "ltr",
            unic_langid::CharacterDirection::TTB => "auto",
        };
        Self::set_root_language(locale.as_str(), direction);
    }

    fn with_installed<R>(f: impl FnOnce(&dyn PageHost) -> R) -> Result<R, EventListenerError> {
        if let Some(binding) = HostBinding::current() {
            return Ok(f(binding.0.as_ref()));
        }
        let Some(fallback) = Self::fallback() else {
            return Err(EventListenerError::NoHost);
        };
        Ok(f(fallback))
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
mod native;
#[cfg(test)]
mod tests {
    use super::*;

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
        let _scope = HostScope::enter(Rc::new(LoopbackHost::default()));

        let seen = Rc::new(RefCell::new(Vec::<Ping>::new()));
        let sink = seen.clone();
        Host::listen(
            "ping",
            Box::new(move |bytes| {
                if let Ok(HostPayload(ping)) = HostPayload::<Ping>::try_from(bytes) {
                    sink.borrow_mut().push(ping);
                }
                true
            }),
        )
        .unwrap();

        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&Ping { value: 7 }).unwrap();
        Host::emit("ping", &bytes).unwrap();
        Host::emit("other", &bytes).unwrap();

        assert_eq!(*seen.borrow(), vec![Ping { value: 7 }]);
    }

    #[test]
    fn an_inactive_listener_is_removed_after_delivery() {
        let host = Rc::new(LoopbackHost::default());
        let _scope = HostScope::enter(host.clone());
        Host::listen("once", Box::new(|_| false)).unwrap();

        Host::emit("once", &[]).unwrap();
        Host::emit("once", &[]).unwrap();

        assert!(host.listeners.borrow().is_empty());
    }

    #[test]
    fn mobile_state_emit_reaches_the_shared_state_listener() {
        let host = Rc::new(LoopbackHost::default());
        let _scope = HostScope::enter(host.clone());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        Host::listen_state::<SnapshotState, _>(move |frame| {
            sink.borrow_mut().push(frame);
            true
        })
        .unwrap();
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
        let _scope = HostScope::enter(host.clone());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        Host::listen_state::<SnapshotState, _>(move |frame| {
            sink.borrow_mut().push(frame);
            true
        })
        .unwrap();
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

        let outer = HostScope::enter(first.clone());
        Host::emit("a", &[]).unwrap();
        {
            let _inner = HostScope::enter(second.clone());
            Host::emit("b", &[]).unwrap();
            Host::emit("c", &[]).unwrap();
        }
        Host::emit("d", &[]).unwrap();
        drop(outer);

        assert_eq!(*first.sent.borrow(), 2, "the outer page sent 'a' and 'd'");
        assert_eq!(*second.sent.borrow(), 2, "the inner page sent 'b' and 'c'");
        assert!(
            matches!(Host::emit("e", &[]), Err(EventListenerError::NoHost)),
            "leaving the last scope leaves no host installed, rather than the first one"
        );
    }
}
