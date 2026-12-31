use crate::components::manager::ManagerView;
use crate::components::page::PageToolbarRow;
use crate::hooks::{use_keyed_versioned_effect, use_ui_state};
use dioxus::prelude::*;
use vmux_api::address::{
    AddressEffectMatch, AddressIntent, PageAddress, PageAddressPublish, PageAddressUiState,
};

#[component]
pub fn PageBreadcrumbs(
    state: PageAddress,
    #[props(default)] onintent: Option<EventHandler<AddressIntent>>,
) -> Element {
    let revision = crate::transport::HostBinding::try_from(())
        .ok()
        .map_or(0, |host| u64::from(&host));
    use_effect(use_reactive!(|(state, revision)| {
        let _ = revision;
        let _ = <()>::try_from(crate::hooks::DeferredSend(&PageAddressPublish {
            address: state.clone(),
        }));
    }));
    let source = use_ui_state::<PageAddressUiState>().state;
    let initial = {
        let state = source.peek();
        state
            .effect
            .as_ref()
            .zip(state.address.as_ref())
            .filter(|(effect, address)| bool::from(AddressEffectMatch(effect, address)))
            .map(|(effect, _)| (effect.owner, effect.revision))
    };
    use_keyed_versioned_effect(
        initial,
        move || {
            let state = source.read();
            let effect = state.effect.as_ref()?;
            let address = state.address.as_ref()?;
            if !bool::from(AddressEffectMatch(effect, address)) {
                return None;
            }
            Some((effect.owner, effect.revision, effect.intent.clone()))
        },
        move |intent| {
            if let Some(onintent) = onintent {
                onintent.call(intent);
            }
        },
    );
    rsx! {}
}

#[component]
pub fn PageToolbar(controls: Vec<ToolbarControl>) -> Element {
    rsx! { PageToolbarRow { class: "[justify-content:safe_flex-end] gap-2 overflow-x-auto px-3".to_string(),
        for (index, control) in controls.into_iter().enumerate() {
            PageToolbarControl { key: "{index}:{control.label}", control }
        }
    } }
}

#[component]
fn PageToolbarControl(control: ToolbarControl) -> Element {
    match control.kind {
        ControlKind::Badge => {
            rsx! { span { class: "px-1 text-ui-xxs tabular-nums text-muted-foreground", "{control.label}" } }
        }
        ControlKind::Search => rsx! {
            crate::components::manager::ManagerSearchAction {
                value: control.value, placeholder: control.label,
                onsearch: move |value| { if let Some(callback) = control.callback { callback.call(value); } },
                onkeydown: None,
            }
        },
        ControlKind::Button => {
            let icon = control.icon;
            rsx! {
                crate::components::button::Button {
                    variant: if control.danger { crate::components::button::ButtonVariant::Destructive } else if control.primary { crate::components::button::ButtonVariant::Primary } else { crate::components::button::ButtonVariant::Ghost },
                    size: crate::components::button::ButtonSize::Xs,
                    r#type: "button", disabled: control.disabled,
                    class: if control.active { "h-7 whitespace-nowrap bg-surface-active" } else { "h-7 whitespace-nowrap" },
                    title: control.label.clone(), aria_label: control.label.clone(),
                    onclick: move |_| { if let Some(callback) = control.callback { callback.call(String::new()); } },
                    if let Some(icon) = icon { crate::icon::LineIconView { icon, class: "size-3.5" } }
                    if icon.is_none() || control.primary || control.danger || control.show_label { span { "{control.label}" } }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct ToolbarChoice {
    pub value: String,
    pub label: String,
    pub icon: String,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum ControlKind {
    #[default]
    Button,
    Search,
    Badge,
}

#[derive(Clone, PartialEq, Default)]
pub struct ToolbarControl {
    pub label: String,
    pub icon: Option<crate::icon::LineIcon>,
    pub value: String,
    pub disabled: bool,
    pub active: bool,
    pub primary: bool,
    pub show_label: bool,
    pub danger: bool,
    pub kind: ControlKind,
    pub callback: Option<EventHandler<String>>,
}

impl<F: FnMut(String) + 'static> From<(String, String, F)> for ToolbarControl {
    fn from((value, placeholder, callback): (String, String, F)) -> Self {
        Self {
            kind: ControlKind::Search,
            value,
            label: placeholder,
            callback: Some(EventHandler::new(callback)),
            ..Default::default()
        }
    }
}

impl<F: FnMut(()) + 'static> From<(String, F)> for ToolbarControl {
    fn from((label, callback): (String, F)) -> Self {
        let callback = EventHandler::new(callback);
        Self {
            label,
            callback: Some(EventHandler::new(move |_| callback.call(()))),
            ..Default::default()
        }
    }
}

impl<F: FnMut(()) + 'static> From<(&str, F)> for ToolbarControl {
    fn from((label, callback): (&str, F)) -> Self {
        Self::from((label.to_string(), callback))
    }
}

impl From<String> for ToolbarControl {
    fn from(label: String) -> Self {
        Self {
            kind: ControlKind::Badge,
            label,
            ..Default::default()
        }
    }
}

impl From<&str> for ToolbarControl {
    fn from(label: &str) -> Self {
        Self::from(label.to_string())
    }
}

pub struct ToolbarViewControls(pub Vec<ToolbarControl>);

impl<F: FnMut(ManagerView) + 'static> From<(ManagerView, String, String, F)>
    for ToolbarViewControls
{
    fn from((view, list_label, grid_label, callback): (ManagerView, String, String, F)) -> Self {
        let callback = EventHandler::new(callback);
        let list = ToolbarControl {
            icon: Some(crate::icon::LineIcon::List),
            active: view == ManagerView::List,
            ..ToolbarControl::from((list_label, move |_| callback.call(ManagerView::List)))
        };
        let grid = ToolbarControl {
            icon: Some(crate::icon::LineIcon::Grid2X2),
            active: view == ManagerView::Grid,
            ..ToolbarControl::from((grid_label, move |_| callback.call(ManagerView::Grid)))
        };
        Self(vec![list, grid])
    }
}

#[component]
pub fn AddressSurface(url: String, onactivate: EventHandler<()>, children: Element) -> Element {
    rsx! {
        div { class: "relative flex h-8 min-w-0 flex-1 items-center",
            button {
                r#type: "button",
                "data-vmux-url-edit": "",
                class: "absolute inset-0 appearance-none rounded-md border-0 bg-transparent outline-none cursor-text focus-visible:bg-surface-subtle",
                title: url.clone(),
                aria_label: url,
                onclick: move |_| onactivate.call(()),
            }
            div {
                class: "pointer-events-none relative flex h-full min-w-0 flex-1 items-center px-1 [&_button]:pointer-events-auto [&_a]:pointer-events-auto [&_input]:pointer-events-auto [&_textarea]:pointer-events-auto [&_select]:pointer-events-auto [&_[role=button]]:pointer-events-auto [&_[role=tab]]:pointer-events-auto [&_[popover]]:pointer-events-auto [&_[contenteditable]]:pointer-events-auto [&_[data-vmux-address-item]]:pointer-events-auto [&_[data-vmux-dropdown-root]]:pointer-events-auto",
                {children}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::UiStateBinding;
    use dioxus::core::{AttributeValue, Mutation};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};
    use std::cell::RefCell;
    use std::future::Future;
    use std::pin::pin;
    use std::rc::Rc;
    use std::task::{Context, Waker};
    use vmux_api::address::AddressEffect;

    #[derive(Clone, Default)]
    struct EffectInputs(Rc<RefCell<Option<Signal<PageAddressUiState>>>>);

    struct EffectFixture {
        dom: VirtualDom,
        inputs: EffectInputs,
    }

    impl EffectFixture {
        fn new() -> Self {
            let inputs = EffectInputs::default();
            let mut dom = VirtualDom::new(EffectPage);
            dom.provide_root_context(inputs.clone());
            dom.rebuild_to_vec();
            let mut fixture = Self { dom, inputs };
            fixture.render();
            fixture
        }

        fn publish(&mut self, state: PageAddressUiState) -> String {
            self.inputs
                .0
                .borrow()
                .expect("mounted effect input")
                .set(state);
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
    fn EffectPage() -> Element {
        let state = use_signal(PageAddressUiState::default);
        let error = use_signal(|| None::<String>);
        let mut received = use_signal(Vec::<String>::new);
        let inputs = use_context::<EffectInputs>();
        use_hook(move || *inputs.0.borrow_mut() = Some(state));
        use_context_provider(|| UiStateBinding { state, error });
        let address = state.read().address.clone().unwrap_or_default();
        let summary = received.read().join(",");
        rsx! {
            PageBreadcrumbs { state: address, onintent: move |intent| {
                if let AddressIntent::Section { id } = intent {
                    received.write().push(id);
                }
            } }
            output { "received={summary}" }
        }
    }

    #[test]
    fn breadcrumb_delivery_keeps_order_per_owner_and_refuses_duplicates() {
        let mut fixture = EffectFixture::new();
        let address = PageAddress {
            owner: 11,
            url: "vmux://one/".into(),
            revision: 1,
            ..Default::default()
        };
        let first = PageAddressUiState {
            address: Some(address.clone()),
            effect: Some(AddressEffect {
                owner: 11,
                url: address.url.clone(),
                address_revision: 1,
                revision: 9,
                intent: AddressIntent::Section { id: "one".into() },
            }),
        };
        assert!(fixture.publish(first.clone()).contains("received=one"));
        assert!(!fixture.publish(first.clone()).contains("received=one,one"));
        let mut second = first;
        second.address.as_mut().unwrap().owner = 22;
        let effect = second.effect.as_mut().unwrap();
        effect.owner = 22;
        effect.revision = 1;
        effect.intent = AddressIntent::Section { id: "two".into() };
        assert!(fixture.publish(second.clone()).contains("received=one,two"));
        assert!(!fixture.publish(second).contains("received=one,two,two"));
    }

    #[test]
    fn mismatched_effect_cannot_poison_the_next_valid_delivery() {
        let mut fixture = EffectFixture::new();
        let address = PageAddress {
            owner: 11,
            url: "vmux://one/".into(),
            revision: 1,
            ..Default::default()
        };
        let mut state = PageAddressUiState {
            address: Some(address.clone()),
            effect: Some(AddressEffect {
                owner: 99,
                url: address.url.clone(),
                address_revision: 1,
                revision: 1000,
                intent: AddressIntent::Section {
                    id: "foreign".into(),
                },
            }),
        };
        assert!(!fixture.publish(state.clone()).contains("foreign"));
        let effect = state.effect.as_mut().unwrap();
        effect.owner = 11;
        effect.revision = 1;
        effect.intent = AddressIntent::Section { id: "valid".into() };
        assert!(fixture.publish(state).contains("received=valid"));
    }

    #[test]
    fn effect_waits_for_its_matching_address_before_becoming_observed() {
        let mut fixture = EffectFixture::new();
        let mut state = PageAddressUiState {
            address: None,
            effect: Some(AddressEffect {
                owner: 11,
                url: "vmux://one/".into(),
                address_revision: 1,
                revision: 1,
                intent: AddressIntent::Section {
                    id: "pending".into(),
                },
            }),
        };
        assert!(!fixture.publish(state.clone()).contains("pending"));
        state.address = Some(PageAddress {
            owner: 11,
            url: "vmux://one/".into(),
            revision: 1,
            ..Default::default()
        });
        assert!(fixture.publish(state.clone()).contains("received=pending"));
        assert!(!fixture.publish(state).contains("received=pending,pending"));
    }

    #[component]
    fn ToolbarPage() -> Element {
        let mut count = use_signal(|| 0);
        rsx! {
            PageToolbar { controls: vec![ToolbarControl::from(("Run", move |_| count.set(count() + 1)))] }
            div { "count={count}" }
        }
    }

    #[test]
    fn page_controls_render_and_update_their_own_page_state() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(ToolbarPage);
        let rendered = dom.rebuild_to_vec();
        let button = rendered
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-label",
                    value: AttributeValue::Text(value),
                    id,
                    ..
                } if value == "Run" => Some(*id),
                _ => None,
            })
            .expect("the page must render its own control");
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            button,
        );
        dom.render_immediate_to_vec();
        assert!(dioxus_ssr::render(&dom).contains("count=1"));
    }
}
