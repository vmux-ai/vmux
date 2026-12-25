use super::*;
use crate::transport::{HostBinding, HostEffect, HostPayload, PageHost};
use dioxus::core::{AttributeValue, ElementId, Mutation, VirtualDom};
use dioxus_html::{
    EventData, SerializedHtmlEventConverter, SerializedMouseData, SerializedResizeData,
    geometry::PixelsSize,
};
use std::{cell::RefCell, rc::Rc};
use vmux_api::BinEvent;

#[derive(Default)]
struct TrailProbe {
    requests: RefCell<Vec<PageAddressRequest>>,
    popup: RefCell<Vec<bool>>,
    scripts: RefCell<Vec<String>>,
}

impl TrailProbe {
    fn binding(self: &Rc<Self>) -> HostBinding {
        let send_probe = Rc::clone(self);
        let effect_probe = Rc::clone(self);
        HostBinding::new(PageHost {
            send: Box::new(move |id, bytes| {
                if id == PageAddressRequest::id()
                    && let Ok(HostPayload(request)) =
                        HostPayload::<PageAddressRequest>::try_from(bytes)
                {
                    send_probe.requests.borrow_mut().push(request);
                }
                Ok(())
            }),
            effect: Some(Box::new(move |effect| {
                if let HostEffect::RunScript { script } = effect {
                    effect_probe.scripts.borrow_mut().push(script);
                }
            })),
            ..PageHost::default()
        })
    }
}

#[test]
fn mounted_trail_installs_and_releases_motion_through_its_page_host() {
    let probe = Rc::new(TrailProbe::default());
    let mut dom = VirtualDom::new(MotionTrail);
    dom.provide_root_context(probe.binding());
    dom.rebuild_to_vec();
    dom.render_immediate_to_vec();
    assert_eq!(probe.scripts.borrow().len(), 1);
    dom.render_immediate_to_vec();
    assert_eq!(probe.scripts.borrow().len(), 1);
    drop(dom);
    assert_eq!(probe.scripts.borrow().len(), 2);
}

#[component]
fn MotionTrail() -> Element {
    let state = PageAddress::default();
    rsx! { AddressTrail { state } }
}

#[component]
fn RoutedTrail() -> Element {
    let probe = use_context::<Rc<TrailProbe>>();
    let mut dismissed = use_signal(|| 0u64);
    rsx! { AddressTrail {
        state: PageAddress {
            owner: 17, revision: 9, url: "vmux://sessions/one".into(),
            current: AddressOption { label: "Sessions".into(), ..Default::default() },
            views: vec![AddressOption {
                label: "Projects".into(),
                intent: Some(AddressIntent::Navigate { url: "vmux://projects/".into() }),
                ..Default::default()
            }],
            fixed: vec![AddressCrumb {
                entry: AddressOption {
                    label: "Docker".into(),
                    intent: Some(AddressIntent::Navigate { url: "vmux://vm/docker".into() }),
                    ..Default::default()
                },
                options: vec![AddressOption {
                    label: "Docker".into(),
                    intent: Some(AddressIntent::Navigate { url: "vmux://vm/docker".into() }),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            checkout: Some(AddressOption { label: "Checkout".into(), ..Default::default() }),
            ..Default::default()
        },
        dismiss_revision: dismissed(),
        onpopup: move |open| probe.popup.borrow_mut().push(open),
    }
    button { id: format!("dismiss-{}", "address"), onclick: move |_| dismissed += 1, "Dismiss" }
    }
}

#[component]
fn ParentTrail() -> Element {
    rsx! { AddressTrail {
        state: PageAddress {
            owner: 17, revision: 9, url: "vmux://projects/one".into(),
            current: AddressOption { label: "Projects".into(), intent: Some(AddressIntent::Navigate { url: "vmux://projects/".into() }), ..Default::default() },
            views: vec![AddressOption { label: "All projects".into(), intent: Some(AddressIntent::Navigate { url: "vmux://projects/".into() }), ..Default::default() }, AddressOption { label: "Recent projects".into(), intent: Some(AddressIntent::Navigate { url: "vmux://projects/recent".into() }), ..Default::default() }],
            ..Default::default()
        }
    } }
}

#[test]
fn parent_breadcrumb_click_navigates_even_when_its_hover_menu_is_open() {
    dioxus::html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let probe = Rc::new(TrailProbe::default());
    let mut dom = VirtualDom::new(ParentTrail);
    dom.provide_root_context(probe.binding());
    let initial = dom.rebuild_to_vec();
    let trigger = initial
        .edits
        .iter()
        .find_map(|edit| match edit {
            Mutation::SetAttribute {
                name: "aria-expanded",
                id,
                ..
            } => Some(*id),
            _ => None,
        })
        .unwrap();
    dom.runtime().handle_event(
        "mouseenter",
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            false,
        ),
        trigger,
    );
    dom.render_immediate_to_vec();
    dom.runtime().handle_event(
        "click",
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        ),
        trigger,
    );
    dom.render_immediate_to_vec();
    assert!(
        matches!(probe.requests.borrow().as_slice(), [PageAddressRequest { owner: 17, revision: 9, url, intent: AddressIntent::Navigate { url: target } }] if url == "vmux://projects/one" && target == "vmux://projects/")
    );
}

#[test]
fn single_destination_breadcrumb_navigates_without_an_empty_popup() {
    dioxus::html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let probe = Rc::new(TrailProbe::default());
    let mut dom = VirtualDom::new(RoutedTrail);
    dom.provide_root_context(probe.binding());
    dom.provide_root_context(probe.clone());
    let initial = dom.rebuild_to_vec();
    let target = initial
        .edits
        .iter()
        .find_map(|edit| match edit {
            Mutation::SetAttribute {
                name: "title",
                value: AttributeValue::Text(value),
                id,
                ..
            } if value == "Docker" => Some(*id),
            _ => None,
        })
        .expect("parent breadcrumb link");
    dom.runtime().handle_event(
        "click",
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        ),
        target,
    );
    dom.render_immediate_to_vec();
    dom.render_immediate_to_vec();
    assert_eq!(probe.requests.borrow().len(), 1);
    assert_eq!(
        probe.requests.borrow()[0].intent,
        AddressIntent::Navigate {
            url: "vmux://vm/docker".into(),
        }
    );
    assert!(!probe.popup.borrow().contains(&true));
    assert!(!dioxus_ssr::render(&dom).contains(&translate("editor-breadcrumb-empty")));
}

#[test]
fn declared_routes_render_navigation_and_popup_capture_without_page_operations() {
    dioxus::html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let probe = Rc::new(TrailProbe::default());
    let mut dom = VirtualDom::new(RoutedTrail);
    dom.provide_root_context(probe.binding());
    dom.provide_root_context(probe.clone());
    let initial = dom.rebuild_to_vec();
    let trigger = initial
        .edits
        .iter()
        .find_map(|edit| match edit {
            Mutation::SetAttribute {
                name: "aria-expanded",
                id,
                ..
            } => Some(*id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("breadcrumb trigger missing: {:?}", initial.edits));
    let dismiss = initial
        .edits
        .iter()
        .find_map(|edit| match edit {
            Mutation::SetAttribute {
                name: "id",
                value: AttributeValue::Text(value),
                id,
                ..
            } if value == "dismiss-address" => Some(*id),
            _ => None,
        })
        .unwrap();
    assert!(dioxus_ssr::render(&dom).contains("Sessions"));
    assert!(!dioxus_ssr::render(&dom).contains(&translate("git-checkout")));
    dom.runtime().handle_event(
        "click",
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        ),
        trigger,
    );
    let opened = dom.render_immediate_to_vec();
    let option = opened
        .edits
        .iter()
        .find_map(|edit| match edit {
            Mutation::SetAttribute {
                name: "data-vmux-dropdown-selected",
                id,
                ..
            } => Some(*id),
            _ => None,
        })
        .unwrap();
    dom.render_immediate_to_vec();
    assert!(probe.popup.borrow().contains(&true));
    dom.runtime().handle_event(
        "click",
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        ),
        option,
    );
    dom.render_immediate_to_vec();
    assert_eq!(
        probe.requests.borrow().as_slice(),
        [PageAddressRequest {
            owner: 17,
            revision: 9,
            url: "vmux://sessions/one".into(),
            intent: AddressIntent::Navigate {
                url: "vmux://projects/".into()
            },
        }]
    );
    dom.render_immediate_to_vec();
    assert_eq!(probe.popup.borrow().last(), Some(&false));
    dom.runtime().handle_event(
        "click",
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        ),
        trigger,
    );
    dom.render_immediate_to_vec();
    dom.render_immediate_to_vec();
    assert_eq!(probe.popup.borrow().last(), Some(&true));
    dom.runtime().handle_event(
        "click",
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        ),
        dismiss,
    );
    dom.render_immediate_to_vec();
    dom.render_immediate_to_vec();
    dom.render_immediate_to_vec();
    assert_eq!(probe.popup.borrow().last(), Some(&false));
}

#[component]
fn SizingAddress() -> Element {
    rsx! { AddressTrail {
        state: PageAddress {
            paths: vec![
                AddressCrumb { entry: AddressOption::file("talks".into(), "/repo/talks".into(), true), ..Default::default() },
                AddressCrumb { entry: AddressOption::file("long-file-name.md".into(), "/repo/talks/long-file-name.md".into(), false), ..Default::default() },
            ],
            ..Default::default()
        },
    } }
}

struct AddressSizing {
    dom: VirtualDom,
    viewport: ElementId,
    measurements: HashMap<String, ElementId>,
}

impl AddressSizing {
    fn mount() -> Self {
        dioxus::html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(SizingAddress);
        let initial = dom.rebuild_to_vec();
        let mut measurements = HashMap::new();
        let mut listeners = Vec::new();
        for edit in initial.edits {
            match edit {
                Mutation::SetAttribute {
                    name: "data-vmux-address-measure",
                    value: AttributeValue::Text(path),
                    id,
                    ..
                } => {
                    measurements.insert(path, id);
                }
                Mutation::NewEventListener { name, id } if name == "resize" => listeners.push(id),
                _ => {}
            }
        }
        let viewport = listeners
            .into_iter()
            .find(|id| !measurements.values().any(|measured| measured == id))
            .unwrap();
        dom.render_immediate_to_vec();
        Self {
            dom,
            viewport,
            measurements,
        }
    }

    fn resize(&mut self, element: ElementId, width: f64) {
        let size = PixelsSize::new(width, 28.0);
        let data = EventData::Resize(SerializedResizeData::new(size, size));
        self.dom
            .runtime()
            .handle_event("resize", Event::new(data.into_any(), false), element);
        self.dom.render_immediate_to_vec();
    }

    fn html(&self) -> String {
        dioxus_ssr::render(&self.dom)
    }
}

#[test]
fn address_measurement_keeps_hidden_directories_measurable_and_ignores_detached_sizes() {
    let mut address = AddressSizing::mount();
    let directory = address.measurements["/repo/talks"];
    let file = address.measurements["/repo/talks/long-file-name.md"];
    address.resize(directory, 60.0);
    address.resize(file, 400.0);
    address.resize(address.viewport, 700.0);
    assert!(!address.html().contains(">…<"));
    address.resize(address.viewport, 430.0);
    assert!(address.html().contains(">…<"));
    let narrow = address.html();
    address.resize(address.viewport, 0.0);
    address.resize(file, 0.0);
    address.resize(address.viewport, 430.25);
    assert_eq!(address.html(), narrow);
    address.resize(directory, 10.0);
    assert!(!address.html().contains(">…<"));
    address.resize(directory, 60.0);
    assert!(address.html().contains(">…<"));
    address.resize(address.viewport, 700.0);
    assert!(!address.html().contains(">…<"));
}

#[test]
fn narrow_addresses_hide_whole_directories_and_keep_the_filename() {
    let paths = ["src", "features", "editor", "very-long-file-name.rs"].map(|name| AddressCrumb {
        entry: AddressOption::file(
            name.to_string(),
            format!("/repo/{name}"),
            !name.ends_with(".rs"),
        ),
        ..Default::default()
    });
    let mut widths = HashMap::new();
    for (crumb, width) in paths.iter().zip([35.0, 60.0, 50.0, 160.0]) {
        widths.insert(crumb.entry.path.clone(), width);
    }
    assert_eq!(
        PathVisibility {
            paths: &paths,
            available: 320.0,
            widths: &widths,
        }
        .start(),
        0
    );
    assert_eq!(
        PathVisibility {
            paths: &paths,
            available: 240.0,
            widths: &widths,
        }
        .start(),
        2
    );
    let start = PathVisibility {
        paths: &paths,
        available: 120.0,
        widths: &widths,
    }
    .start();
    assert_eq!(
        paths[start..]
            .iter()
            .map(|crumb| crumb.entry.label.as_str())
            .collect::<Vec<_>>(),
        ["very-long-file-name.rs"]
    );
}
