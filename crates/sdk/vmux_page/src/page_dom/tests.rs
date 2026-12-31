use std::any::Any;
use std::cell::Cell;
use std::future::ready;
use std::pin::Pin;
use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_core::ElementId;
use dioxus_html::{EventData, HtmlEvent, SerializedMouseData};
use vmux_ui::components::page_address::AddressSurface;
use vmux_ui::transport::{HostBinding, PageHost};

use super::*;

#[derive(Default)]
struct BindingHost(Cell<usize>);

impl BindingHost {
    fn binding(self: &Rc<Self>) -> HostBinding {
        let host = Rc::clone(self);
        HostBinding::from(PageHost {
            send: Box::new(move |_, _| {
                host.0.set(host.0.get() + 1);
                Ok(())
            }),
            ..PageHost::default()
        })
    }
}

#[component]
fn BoundPage() -> Element {
    (consume_context::<HostBinding>().0.send)("binding", &[]).unwrap();
    rsx! {}
}

#[component]
fn MountWithinAnotherPage() -> Element {
    let host = consume_context::<Rc<BindingHost>>();
    let mut page = PageDom::from((
        BoundPage as PageComponent,
        crate::Instance::default(),
        host.binding(),
    ));
    let _ = Vec::<u8>::from(&mut page);
    rsx! {}
}

#[test]
fn mounting_a_page_binds_its_host_instead_of_the_callers_context() {
    let outer = Rc::new(BindingHost::default());
    let inner = Rc::new(BindingHost::default());
    let mut dom = VirtualDom::new(MountWithinAnotherPage);
    dom.provide_root_context(outer.binding());
    dom.provide_root_context(inner.clone());
    dom.rebuild_in_place();
    assert_eq!(outer.0.get(), 0);
    assert_eq!(inner.0.get(), 1);
}

#[derive(Clone, Default)]
struct AddressClicks {
    url: Rc<Cell<usize>>,
    item: Rc<Cell<usize>>,
}

#[component]
fn ClickableAddress() -> Element {
    let clicks = consume_context::<AddressClicks>();
    let url = clicks.url;
    let item = clicks.item;
    rsx! {
        AddressSurface {
            url: "vmux://settings/".to_string(),
            onactivate: move |_| url.set(url.get() + 1),
            button { id: "address-navigation-item".to_string(), onclick: move |_| item.set(item.get() + 1), "Settings" }
        }
    }
}

#[test]
fn address_background_and_navigation_buttons_have_independent_click_events() {
    let clicks = AddressClicks::default();
    let provided = clicks.clone();
    let mut page = PageDom::from((
        ClickableAddress as PageComponent,
        crate::Instance::from(move |scope: crate::PageScope<'_>| (&scope).extend([provided])),
    ));
    let initial = page.dom.rebuild_to_vec();
    let background = initial
        .edits
        .iter()
        .find_map(|edit| match edit {
            dioxus_core::Mutation::SetAttribute {
                name: "title",
                value: dioxus_core::AttributeValue::Text(value),
                id,
                ..
            } if value == "vmux://settings/" => Some(*id),
            _ => None,
        })
        .unwrap();
    let navigation = initial
        .edits
        .iter()
        .find_map(|edit| match edit {
            dioxus_core::Mutation::SetAttribute {
                name: "id",
                value: dioxus_core::AttributeValue::Text(value),
                id,
                ..
            } if value == "address-navigation-item" => Some(*id),
            _ => None,
        })
        .unwrap();
    let _ = EventOutcome::from((&mut page, click_on(background), ()));
    assert_eq!(clicks.url.get(), 1);
    assert_eq!(clicks.item.get(), 0);
    let _ = EventOutcome::from((&mut page, click_on(navigation), ()));
    assert_eq!(clicks.item.get(), 1);
    assert_eq!(clicks.url.get(), 1);
}

#[component]
fn Static() -> Element {
    rsx! { div { "hello" } }
}

#[component]
fn InstanceContext() -> Element {
    let value = consume_context::<String>();
    rsx! { div { "{value}" } }
}

#[derive(Clone, Default)]
struct ActiveScopes(Rc<Cell<usize>>);

impl ActiveScopes {
    fn enter(&self) {
        self.0.set(self.0.get() + 1);
    }

    fn leave(&self) {
        self.0.set(self.0.get() - 1);
    }
}

#[component]
fn Tracked() -> Element {
    let scopes = consume_context::<ActiveScopes>();
    let mounted = scopes.clone();
    use_hook(move || mounted.enter());
    use_drop(move || scopes.leave());
    rsx! { div { "tracked" } }
}

#[test]
fn full_rebuild_releases_the_previous_component_scopes() {
    let scopes = ActiveScopes::default();
    let provided = scopes.clone();
    let mut page = PageDom::from((
        Tracked as PageComponent,
        crate::Instance::from(move |scope: crate::PageScope<'_>| {
            (&scope).extend([provided.clone()]);
        }),
    ));
    let _ = Vec::<u8>::from(&mut page);
    assert_eq!(scopes.0.get(), 1);
    page.unflushed = false;
    let _ = Vec::<u8>::from(&mut page);

    assert_eq!(scopes.0.get(), 1);
    drop(page);
    assert_eq!(scopes.0.get(), 0);
}

#[test]
fn document_recovery_reapplies_the_latest_instance_context() {
    let mut page = PageDom::from((
        InstanceContext as PageComponent,
        crate::Instance::from(|scope: crate::PageScope<'_>| (&scope).extend(["first".to_string()])),
    ));
    let _ = Vec::<u8>::from(&mut page);
    page.unflushed = false;
    let _ = PageDomRebound::from((
        &mut page,
        crate::Instance::from(|scope: crate::PageScope<'_>| {
            (&scope).extend(["updated".to_string()]);
        }),
    ));
    let recovered = Vec::<u8>::from(&mut page);

    assert!(String::from_utf8_lossy(&recovered).contains("updated"));
    assert!(!String::from_utf8_lossy(&recovered).contains("first"));
}

#[test]
fn a_first_render_describes_a_document_that_does_not_exist_yet() {
    let mut page = PageDom::from((Static as PageComponent, crate::Instance::default()));

    assert!(
        !Vec::<u8>::from(&mut page).is_empty(),
        "the document starts empty, so the first render has to say how to fill it"
    );
}

#[test]
fn a_render_that_changes_nothing_sends_nothing() {
    let mut page = PageDom::from((Static as PageComponent, crate::Instance::default()));
    let _ = Vec::<u8>::from(&mut page);
    page.unflushed = false;

    assert!(
        Option::<Vec<u8>>::from(&mut page).is_none(),
        "an unchanged page must not keep the document busy applying empty batches"
    );
}

#[test]
fn no_further_batch_is_produced_until_the_last_one_is_acknowledged() {
    #[component]
    fn Counting() -> Element {
        let mut count = use_signal(|| 0);
        rsx! { button { onclick: move |_| count += 1, "{count}" } }
    }

    let mut page = PageDom::from((Counting as PageComponent, crate::Instance::default()));
    let _ = Vec::<u8>::from(&mut page);
    let _ = EventOutcome::from((&mut page, click_on(ElementId(1)), ()));

    assert!(
        Option::<Vec<u8>>::from(&mut page).is_none(),
        "the first batch is still unacknowledged, so the effects of this render would read a stale document"
    );

    page.unflushed = false;
    assert!(
        Option::<Vec<u8>>::from(&mut page).is_some(),
        "once acknowledged, the pending change has to reach the document"
    );
}

#[test]
fn a_controlled_field_carries_its_new_value_to_the_document() {
    #[component]
    fn Field() -> Element {
        let mut text = use_signal(String::new);
        rsx! {
            button { onclick: move |_| text.set("recalled".to_string()) }
            textarea { value: "{text}" }
        }
    }

    let mut page = PageDom::from((Field as PageComponent, crate::Instance::default()));
    let _ = Vec::<u8>::from(&mut page);
    page.unflushed = false;
    let _ = EventOutcome::from((&mut page, click_on(ElementId(1)), ()));
    let batch = Option::<Vec<u8>>::from(&mut page)
        .expect("the press changed the field, so something must go out");

    assert!(
        String::from_utf8_lossy(&batch).contains("recalled"),
        "a field the reader cannot edit by hand is only ever set by its state, so a batch \
         that leaves the new text out leaves the field showing the old one for good"
    );
}

#[test]
fn updating_an_instance_renders_again_without_rebuilding_the_dom() {
    let mut page = PageDom::from((
        InstanceContext as PageComponent,
        crate::Instance::from(|scope: crate::PageScope<'_>| (&scope).extend(["first".to_string()])),
    ));
    let _ = Vec::<u8>::from(&mut page);
    page.unflushed = false;
    let _ = PageDomRebound::from((
        &mut page,
        crate::Instance::from(|scope: crate::PageScope<'_>| {
            (&scope).extend(["second".to_string()])
        }),
    ));

    let batch = Option::<Vec<u8>>::from(&mut page).expect("the changed context dirties the page");
    assert!(String::from_utf8_lossy(&batch).contains("second"));
}

#[test]
fn a_handler_that_prevents_the_default_is_reported_to_the_page() {
    #[component]
    fn Preventing() -> Element {
        rsx! { a { onclick: |event: Event<MouseData>| event.prevent_default(), "link" } }
    }

    let mut page = PageDom::from((Preventing as PageComponent, crate::Instance::default()));
    let _ = Vec::<u8>::from(&mut page);

    assert!(
        EventOutcome::from((&mut page, click_on(ElementId(1)), ())).prevent_default,
        "a page that blocks navigation depends on this answer arriving before it returns"
    );
}

#[test]
fn a_handler_that_does_not_prevent_the_default_lets_the_browser_act() {
    #[component]
    fn Plain() -> Element {
        rsx! { a { onclick: |_| {}, "link" } }
    }

    let mut page = PageDom::from((Plain as PageComponent, crate::Instance::default()));
    let _ = Vec::<u8>::from(&mut page);

    assert!(!EventOutcome::from((&mut page, click_on(ElementId(1)), ())).prevent_default);
}

#[test]
fn an_event_for_an_element_that_has_no_handler_is_answered_rather_than_dropped() {
    let mut page = PageDom::from((Static as PageComponent, crate::Instance::default()));
    let _ = Vec::<u8>::from(&mut page);

    assert!(
        !EventOutcome::from((&mut page, click_on(ElementId(9999)), ())).prevent_default,
        "the page blocks on the reply, so an unrecognised element still has to be answered"
    );
}

#[test]
fn a_mounted_element_reaches_the_page_able_to_answer_for_itself() {
    #[derive(Clone, Default)]
    struct Focusable(Rc<Cell<bool>>);

    impl dioxus_html::RenderedElementBacking for Focusable {
        fn as_any(&self) -> &dyn Any {
            self
        }

        fn set_focus(
            &self,
            _: bool,
        ) -> Pin<Box<dyn Future<Output = dioxus_html::MountedResult<()>>>> {
            self.0.set(true);
            Box::pin(ready(Ok(())))
        }
    }

    #[component]
    fn Mounting() -> Element {
        rsx! {
            div {
                onmounted: move |event: Event<MountedData>| {
                    drop(event.data().set_focus(true));
                },
            }
        }
    }

    let backing = Focusable::default();
    let mut page = PageDom::from((Mounting as PageComponent, crate::Instance::default()));
    let _ = Vec::<u8>::from(&mut page);
    let _ = EventOutcome::from((
        &mut page,
        HtmlEvent {
            element: ElementId(1),
            name: "mounted".to_string(),
            bubbles: false,
            data: EventData::Mounted,
        },
        backing.clone(),
    ));

    assert!(
        backing.0.get(),
        "the page asked its own element to take focus; a backing that never arrives makes \
         that a silent no-op, and the page cannot be typed in"
    );
}

fn click_on(element: ElementId) -> HtmlEvent {
    HtmlEvent {
        element,
        name: "click".to_string(),
        bubbles: true,
        data: EventData::Mouse(SerializedMouseData::default()),
    }
}
