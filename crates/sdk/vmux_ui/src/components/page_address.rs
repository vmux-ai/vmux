use crate::components::manager::ManagerView;
use crate::components::page::PageToolbarRow;
use crate::hooks::{use_keyed_versioned_effect, use_ui_state};
use dioxus::prelude::*;
use vmux_api::address::{AddressIntent, PageAddress, PageAddressPublish, PageAddressUiState};

#[component]
pub fn PageBreadcrumbs(
    state: PageAddress,
    #[props(default)] onintent: Option<EventHandler<AddressIntent>>,
) -> Element {
    let revision =
        crate::transport::HostBinding::current().map_or(0, |host| host.navigation_revision());
    use_effect(use_reactive!(|(state, revision)| {
        let _ = revision;
        let _ = crate::hooks::DeferredSend::new(&PageAddressPublish {
            address: state.clone(),
        })
        .send();
    }));
    let source = use_ui_state::<PageAddressUiState>().state;
    let initial = {
        let state = source.peek();
        state
            .effect
            .as_ref()
            .zip(state.address.as_ref())
            .filter(|(effect, address)| effect.matches(address))
            .map(|(effect, _)| (effect.owner, effect.revision))
    };
    use_keyed_versioned_effect(
        initial,
        move || {
            let state = source.read();
            let effect = state.effect.as_ref()?;
            let address = state.address.as_ref()?;
            if !effect.matches(address) {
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
            PageToolbarControl { key: "{index}:{control.description.label}", control }
        }
    } }
}

#[component]
fn PageToolbarControl(control: ToolbarControl) -> Element {
    let description = control.description;
    match description.kind {
        ControlKind::Badge => {
            rsx! { span { class: "px-1 text-ui-xxs tabular-nums text-muted-foreground", "{description.label}" } }
        }
        ControlKind::Search => rsx! {
            crate::components::manager::ManagerSearchAction {
                value: description.value, placeholder: description.label,
                onsearch: move |value| { if let Some(callback) = control.callback { callback.call(value); } },
                onkeydown: None,
            }
        },
        ControlKind::Button => {
            let icon = description.icon.parse::<crate::icon::LineIcon>().ok();
            rsx! {
                crate::components::button::Button {
                    variant: if control.danger { crate::components::button::ButtonVariant::Destructive } else if description.primary { crate::components::button::ButtonVariant::Primary } else { crate::components::button::ButtonVariant::Ghost },
                    size: crate::components::button::ButtonSize::Xs,
                    r#type: "button", disabled: description.disabled,
                    class: if description.active { "h-7 whitespace-nowrap bg-surface-active" } else { "h-7 whitespace-nowrap" },
                    title: description.label.clone(), aria_label: description.label.clone(),
                    onclick: move |_| { if let Some(callback) = control.callback { callback.call(String::new()); } },
                    if let Some(icon) = icon { crate::icon::LineIconView { icon, class: "size-3.5" } }
                    if icon.is_none() || description.primary || control.danger || description.show_label { span { "{description.label}" } }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq, Default)]
struct ControlDescription {
    label: String,
    icon: String,
    value: String,
    disabled: bool,
    active: bool,
    primary: bool,
    show_label: bool,
    kind: ControlKind,
}

#[derive(Clone, PartialEq)]
pub struct ToolbarChoice {
    pub value: String,
    pub label: String,
    pub icon: String,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum ControlKind {
    #[default]
    Button,
    Search,
    Badge,
}

#[derive(Clone, PartialEq)]
pub struct ToolbarControl {
    description: ControlDescription,
    callback: Option<EventHandler<String>>,
    pub danger: bool,
}

impl<F: FnMut(String) + 'static> From<(String, String, F)> for ToolbarControl {
    fn from((value, placeholder, callback): (String, String, F)) -> Self {
        Self {
            description: ControlDescription {
                kind: ControlKind::Search,
                value,
                label: placeholder,
                ..Default::default()
            },
            callback: Some(EventHandler::new(callback)),
            danger: false,
        }
    }
}

impl ToolbarControl {
    pub fn button(label: impl Into<String>, callback: impl FnMut(()) + 'static) -> Self {
        let callback = EventHandler::new(callback);
        Self {
            description: ControlDescription {
                label: label.into(),
                ..Default::default()
            },
            callback: Some(EventHandler::new(move |_| callback.call(()))),
            danger: false,
        }
    }

    pub fn badge(label: impl Into<String>) -> Self {
        Self {
            description: ControlDescription {
                kind: ControlKind::Badge,
                label: label.into(),
                ..Default::default()
            },
            callback: None,
            danger: false,
        }
    }

    pub fn view(
        view: ManagerView,
        list_label: String,
        grid_label: String,
        callback: impl FnMut(ManagerView) + 'static,
    ) -> Vec<Self> {
        let callback = EventHandler::new(callback);
        let mut list = Self::button(list_label, move |_| callback.call(ManagerView::List))
            .icon(crate::icon::LineIcon::List);
        list.description.active = view == ManagerView::List;
        let mut grid = Self::button(grid_label, move |_| callback.call(ManagerView::Grid))
            .icon(crate::icon::LineIcon::Grid2X2);
        grid.description.active = view == ManagerView::Grid;
        vec![list, grid]
    }

    pub fn board(
        view: ManagerView,
        list_label: String,
        board_label: String,
        callback: impl FnMut(ManagerView) + 'static,
    ) -> Vec<Self> {
        let mut controls = Self::view(view, list_label, board_label, callback);
        if let Some(board) = controls.last_mut() {
            board.description.icon = "Columns3".into();
        }
        controls
    }

    pub fn icon(mut self, icon: crate::icon::LineIcon) -> Self {
        self.description.icon = format!("{icon:?}");
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.description.disabled = disabled;
        self
    }

    pub fn primary(mut self) -> Self {
        self.description.primary = true;
        self
    }

    pub fn text(mut self) -> Self {
        self.description.show_label = true;
        self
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
            PageToolbar { controls: vec![ToolbarControl::button("Run", move |_| count.set(count() + 1))] }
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
