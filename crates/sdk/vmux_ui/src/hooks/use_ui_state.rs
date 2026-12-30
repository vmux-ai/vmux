use crate::listener_guard::{DeliveredEvent, GuardedListener};
use crate::transport::event_listener::{EventListenerError, send};
use crate::transport::{HostBinding, HostPayload};
use dioxus::core::{Runtime, current_scope_id};
use dioxus::prelude::*;
use rkyv::api::high::{HighDeserializer, HighValidator};
use rkyv::bytecheck::CheckBytes;
use rkyv::rancor;
use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem;
use std::rc::Rc;
use vmux_api::{UiState, UiStateFrame};

#[derive(Clone, Default)]
pub struct UiStateSnapshots(Rc<RefCell<SnapshotValues>>);

#[derive(Default)]
struct SnapshotValues {
    values: HashMap<TypeId, Box<dyn Any>>,
    readers: HashMap<TypeId, Box<dyn Fn() -> Option<Box<dyn Any>>>>,
}

impl UiStateSnapshots {
    pub fn capture(&self) {
        let readers = mem::take(&mut self.0.borrow_mut().readers);
        let mut values = HashMap::new();
        for (id, read) in readers {
            if let Some(value) = read() {
                values.insert(id, value);
            }
        }
        self.0.borrow_mut().values = values;
    }

    pub fn finish_restore(&self) {
        self.0.borrow_mut().values.clear();
    }
}

pub struct UiStateBinding<T> {
    pub state: Signal<T>,
    pub error: Signal<Option<String>>,
}

impl<T> UiStateBinding<T>
where
    T: 'static,
{
    pub fn use_context() -> Self {
        use_context::<Self>()
    }

    pub fn use_selector<S>(self, select: impl Fn(&T) -> S + 'static) -> Memo<S>
    where
        S: Clone + PartialEq + 'static,
    {
        use_memo(move || select(&self.state.read()))
    }
}

impl<T> Clone for UiStateBinding<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for UiStateBinding<T> {}

struct InitialState<T>(T);

impl<T: UiState + Default> From<Option<&UiStateSnapshots>> for InitialState<T> {
    fn from(snapshots: Option<&UiStateSnapshots>) -> Self {
        let Some(snapshots) = snapshots else {
            return Self(T::default());
        };
        let snapshots = snapshots.0.borrow();
        if let Some(read) = snapshots.readers.get(&TypeId::of::<T>())
            && let Some(value) = read()
            && let Ok(value) = value.downcast::<T>()
        {
            return Self(*value);
        }
        Self(
            snapshots
                .values
                .get(&TypeId::of::<T>())
                .and_then(|value| value.downcast_ref::<T>())
                .cloned()
                .unwrap_or_default(),
        )
    }
}

pub fn use_ui_state<T>() -> UiStateBinding<T>
where
    T: UiState + rkyv::Archive + Default + 'static,
    T::Archived: rkyv::Deserialize<T, HighDeserializer<rancor::Error>>
        + for<'a> CheckBytes<HighValidator<'a, rancor::Error>>,
    UiStateFrame<T, T::Update>: rkyv::Archive,
    <UiStateFrame<T, T::Update> as rkyv::Archive>::Archived: rkyv::Deserialize<UiStateFrame<T, T::Update>, HighDeserializer<rancor::Error>>
        + for<'a> CheckBytes<HighValidator<'a, rancor::Error>>,
{
    let inherited = use_hook(try_consume_context::<UiStateBinding<T>>);
    if let Some(binding) = inherited {
        return binding;
    }
    let snapshots = try_consume_context::<UiStateSnapshots>();
    let initial = snapshots.clone();
    let mut state = use_signal(move || InitialState::<T>::from(initial.as_ref()).0);
    use_hook(move || {
        if let Some(snapshots) = snapshots {
            snapshots.0.borrow_mut().readers.insert(
                TypeId::of::<T>(),
                Box::new(move || {
                    let value = state.try_peek().ok()?.retained()?;
                    Some(Box::new(value) as Box<dyn Any>)
                }),
            );
        }
    });
    let listener = use_hook(|| {
        GuardedListener::from(move |frame: UiStateFrame<T, T::Update>| match frame {
            UiStateFrame::Snapshot(snapshot) => state.set(snapshot),
            UiStateFrame::Updates(updates) => {
                state.write().apply_updates(updates);
            }
        })
    });
    let listener_guard = listener.guard.clone();
    use_drop(move || listener_guard.active.set(false));
    let mut error = use_signal(|| None::<String>);
    let mut listening = use_signal(|| false);
    use_effect(move || {
        if listening() {
            return;
        }
        let listener = listener.clone();
        let Some(runtime) = Runtime::try_current() else {
            error.set(Some("use_ui_state: no Dioxus runtime".into()));
            return;
        };
        let scope = current_scope_id();
        let typed_listener = listener.clone();
        let typed_runtime = runtime.clone();
        let listen_result = match HostBinding::current() {
            Some(binding) => {
                let host = binding.0.as_ref();
                let typed = if let Some(handler) = &host.listen_typed {
                    handler(
                        T::id(),
                        Box::new(move |value| {
                            value
                                .downcast_ref::<UiStateFrame<T, T::Update>>()
                                .is_none_or(|frame| {
                                    typed_runtime.in_scope(scope, || {
                                        DeliveredEvent::from((&typed_listener, frame.clone())).0
                                    })
                                })
                        }),
                    )
                    .map(|_| ())
                } else {
                    Ok(())
                };
                typed.and_then(|()| {
                    (host.listen)(
                        T::id(),
                        Box::new(move |bytes| {
                            HostPayload::try_from(bytes)
                                .ok()
                                .is_none_or(|HostPayload(frame)| {
                                    runtime.in_scope(scope, || {
                                        DeliveredEvent::from((&listener, frame)).0
                                    })
                                })
                        }),
                    )
                })
            }
            None => Err(EventListenerError::NoHost),
        };
        match listen_result {
            Ok(()) => {
                listening.set(true);
                error.set(None);
                if let Err(cause) = send(&vmux_api::PageReady) {
                    error.set(Some(format!("page ready emit failed: {cause}")));
                }
            }
            Err(cause) => {
                error.set(Some(format!("host listen failed: {cause}")));
            }
        }
    });
    let binding = UiStateBinding { state, error };
    use_context_provider(|| binding);
    binding
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Waker};

    use super::*;
    use crate::transport::{BytesListener, HostBinding, PageHost};
    use vmux_api::BinEvent;

    #[vmux_api::ui_state(Default, Eq)]
    struct SharedState {
        value: u32,
    }

    #[derive(Default)]
    struct PreviewHost {
        listeners: RefCell<Vec<BytesListener>>,
    }

    impl PreviewHost {
        fn binding(self: &Rc<Self>) -> HostBinding {
            let host = Rc::clone(self);
            HostBinding::new(PageHost {
                listen: Box::new(move |id, listener| {
                    if id == SharedState::id() {
                        host.listeners.borrow_mut().push(listener);
                    }
                    Ok(())
                }),
                ..PageHost::default()
            })
        }
    }

    #[derive(Clone, Default)]
    struct Visibility(Rc<RefCell<Option<Signal<bool>>>>);

    struct Preview {
        host: Rc<PreviewHost>,
        dom: VirtualDom,
        visible: Visibility,
    }

    impl Preview {
        fn new() -> Self {
            let host = Rc::new(PreviewHost::default());
            let visible = Visibility::default();
            let mut dom = VirtualDom::new(Root);
            dom.provide_root_context(host.binding());
            dom.provide_root_context(visible.clone());
            dom.rebuild_to_vec();
            let mut preview = Self { host, dom, visible };
            preview.render();
            preview
        }

        fn publish(&mut self, value: u32) -> String {
            let frame = UiStateFrame::<SharedState, <SharedState as UiState>::Update>::Snapshot(
                SharedState { value },
            );
            let bytes = rkyv::to_bytes::<rancor::Error>(&frame).unwrap();
            for listener in self.host.listeners.borrow_mut().iter_mut() {
                listener(&bytes);
            }
            self.render()
        }

        fn show(&mut self, visible: bool) -> String {
            self.visible.0.borrow().unwrap().set(visible);
            self.render()
        }

        fn render(&mut self) -> String {
            for _ in 0..4 {
                let mut context = Context::from_waker(Waker::noop());
                let _ = pin!(self.dom.wait_for_work()).poll(&mut context);
                self.dom.render_immediate_to_vec();
            }
            dioxus_ssr::render(&self.dom)
        }
    }

    #[component]
    fn Root() -> Element {
        use_ui_state::<SharedState>();
        let visible = use_signal(|| true);
        let control = use_context::<Visibility>();
        use_hook(move || *control.0.borrow_mut() = Some(visible));
        rsx! { div { if visible() { Child {} } } }
    }

    #[component]
    fn Child() -> Element {
        let binding = use_ui_state::<SharedState>();
        let value = binding.use_selector(|state| state.value);
        rsx! { span { "value={value}" } }
    }

    #[test]
    fn child_replacement_reuses_one_listener_and_receives_the_latest_root_snapshot() {
        let mut preview = Preview::new();
        assert_eq!(preview.host.listeners.borrow().len(), 1);
        assert!(preview.publish(7).contains("value=7"));
        assert!(!preview.show(false).contains("value="));
        preview.publish(9);
        assert!(preview.show(true).contains("value=9"));
        assert_eq!(preview.host.listeners.borrow().len(), 1);
    }
}
