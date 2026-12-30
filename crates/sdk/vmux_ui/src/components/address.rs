use std::{collections::HashMap, rc::Rc};

use dioxus::core::current_scope_id;
use dioxus::prelude::*;
use vmux_api::address::{
    AddressCrumb, AddressIntent, AddressOption, PageAddress, PageAddressRequest,
};

use crate::components::avatar::IdentityOrb;
use crate::components::breadcrumb::{BreadcrumbDropdown, BreadcrumbItem, BreadcrumbSeparator};
use crate::components::dropdown::{DropdownOpenMode, DropdownOption};
use crate::components::manager::{ManagerAddButton, ManagerIconButton};
use crate::file_icon::TypeIcon;
use crate::hooks::send;
use crate::i18n::translate;
use crate::icon::{BuiltinIconView, LineIcon, LineIconView};
use crate::scroll::{PreloadDecision, ScrollPreload};
use crate::transport::{HostBinding, HostEffect};

#[component]
pub fn AddressTrail(
    state: PageAddress,
    #[props(default)] onpopup: Option<EventHandler<bool>>,
    #[props(default)] dismiss_revision: u64,
) -> Element {
    let mut open = use_signal(|| None::<String>);
    let mut observed_dismiss = use_signal(|| dismiss_revision);
    let identity = (state.owner, state.document_url().to_string());
    let mut previous = use_signal(|| identity.clone());
    use_effect(use_reactive!(|(identity, dismiss_revision)| {
        if *previous.peek() != identity || *observed_dismiss.peek() != dismiss_revision {
            previous.set(identity.clone());
            observed_dismiss.set(dismiss_revision);
            open.set(None);
        }
    }));
    use_effect(move || {
        let active = open().is_some();
        if let Some(onpopup) = onpopup {
            onpopup.call(active);
        }
    });
    use_drop(move || {
        if let Some(onpopup) = onpopup {
            onpopup.call(false);
        }
    });
    let mut available = use_signal(|| 0.0);
    let mut widths = use_signal(HashMap::<String, f64>::new);
    let measurement_open = use_signal(|| None::<String>);
    let root_id = format!("vmux-address-{}", current_scope_id().0);
    let motion_id = root_id.clone();
    use_effect(move || {
        let script = include_str!("address_motion.js")
            .replace("__VMUX_ADDRESS_ROOT__", &format!("{motion_id:?}"))
            .replace(
                "__VMUX_ADDRESS_DURATION__",
                &crate::motion::Motion::LAYOUT_MS.to_string(),
            );
        HostBinding::emit_effect(HostEffect::RunScript { script });
    });
    let motion_id = root_id.clone();
    use_drop(move || {
        HostBinding::emit_effect(HostEffect::RunScript {
            script: format!("globalThis.__vmuxAddressMotion?.get({motion_id:?})?.();"),
        });
    });
    let visible = usize::from(&PathVisibility {
        paths: &state.paths,
        available: available(),
        widths: &widths.read(),
    });
    let requests = AddressSender::from(&state);
    let current_is_parent = matches!(&state.current.intent, Some(AddressIntent::Navigate { url }) if url.trim_end_matches('/') != state.document_url().trim_end_matches('/'));
    rsx! {
        nav {
            id: root_id,
            class: "relative flex h-7 min-w-0 flex-1 items-center gap-1 text-xs",
            aria_label: translate("editor-breadcrumb"),
            onclick: move |event: MouseEvent| event.stop_propagation(),
            span { class: "flex min-w-0 shrink items-center", "data-vmux-crumb-key": "page",
              AddressMenu {
                id: "page".to_string(),
                crumb: AddressCrumb {
                    entry: state.current.clone(), options: state.views.clone(),
                    ..Default::default()
                },
                requests: requests.clone(), open,
                navigate_on_click: current_is_parent,
              }
            }
            for (index, crumb) in state.fixed.iter().enumerate() {
                span { key: "fixed-{index}", class: "flex min-w-0 shrink items-center gap-1",
                    "data-vmux-crumb-key": "fixed-{index}",
                    BreadcrumbSeparator {}
                    AddressMenu { id: format!("fixed-{index}"), crumb: crumb.clone(), requests: requests.clone(), open }
                }
            }
            if !state.paths.is_empty() { BreadcrumbSeparator {} }
            div {
                class: "flex min-w-0 flex-1 items-center overflow-x-auto [contain:inline-size] [scrollbar-width:none] [mask-image:linear-gradient(to_right,black_calc(100%_-_1rem),transparent)]",
                onresize: move |event: Event<ResizeData>| {
                    if let Ok(size) = event.get_border_box_size() && size.width.is_finite() && size.width > 0.0 && (*available.peek() - size.width).abs() > 0.5 { available.set(size.width); }
                },
                if visible > 0 {
                    AddressMenu {
                        id: "hidden".to_string(),
                        crumb: AddressCrumb { entry: AddressOption { label: "…".to_string(), label_key: String::new(), ..Default::default() }, options: state.paths[..visible].iter().map(|crumb| crumb.entry.clone()).collect(), ..Default::default() },
                        requests: requests.clone(), open,
                    }
                    BreadcrumbSeparator {}
                }
                for (index, crumb) in state.paths.iter().enumerate().skip(visible) {
                    {
                        rsx! {
                            span {
                                key: "path-{index}", class: "flex shrink-0 items-center",
                                "data-vmux-crumb-key": "path-{index}",
                                AddressMenu { id: format!("path-{}", crumb.entry.path), crumb: crumb.clone(), requests: requests.clone(), open, preserve_name: true }
                                if index + 1 < state.paths.len() { BreadcrumbSeparator {} }
                            }
                        }
                    }
                }
            }
            for (index, crumb) in state.symbols.iter().enumerate() {
                span { key: "symbol-{index}", class: "flex min-w-0 shrink items-center gap-1",
                    "data-vmux-crumb-key": "symbol-{index}",
                    BreadcrumbSeparator {}
                    AddressMenu { id: format!("symbol-{index}"), crumb: crumb.clone(), requests: requests.clone(), open }
                }
            }
            div {
                class: "pointer-events-none invisible absolute left-0 top-0 flex w-max items-center",
                aria_hidden: "true",
                inert: true,
                for (index, crumb) in state.paths.iter().enumerate().skip(state.paths.len().saturating_sub(PathVisibility::MAX_PATHS)) {
                    {
                        let path = crumb.entry.path.clone();
                        rsx! {
                            span {
                                key: "{path}", class: "flex shrink-0 items-center",
                                "data-vmux-address-measure": path.clone(),
                                onresize: move |event: Event<ResizeData>| {
                                    if let Ok(size) = event.get_border_box_size() && size.width.is_finite() && size.width > 0.0 && widths.peek().get(&path).is_none_or(|width| (width - size.width).abs() > 0.5) { widths.write().insert(path.clone(), size.width); }
                                },
                                AddressMenu { id: format!("measure-{}", crumb.entry.path), crumb: crumb.clone(), requests: requests.clone(), open: measurement_open, preserve_name: true }
                                if index + 1 < state.paths.len() { BreadcrumbSeparator {} }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn AddressControls(state: PageAddress) -> Element {
    let requests = AddressSender::from(&state);
    let search = requests.clone();
    rsx! {
        if let Some(checkout) = &state.checkout {
            {
                let intent = checkout.intent.clone();
                rsx! { ManagerAddButton {
                    label: translate("git-checkout"), icon: LineIcon::GitBranch,
                    onclick: move |_| { if let Some(intent) = &intent { let _ = send(&PageAddressRequest { owner: requests.owner, revision: requests.revision, url: requests.url.to_string(), intent: intent.clone() }); } },
                } }
            }
        }
        if state.search_available { ManagerIconButton {
            label: translate("editor-show-search"), active: state.search_active,
            onclick: move |_| { let _ = send(&PageAddressRequest { owner: search.owner, revision: search.revision, url: search.url.to_string(), intent: AddressIntent::Search }); },
            LineIconView { icon: LineIcon::Search, class: "size-3.5" }
        } }
    }
}

#[component]
fn AddressMenu(
    id: String,
    crumb: AddressCrumb,
    requests: AddressSender,
    mut open: Signal<Option<String>>,
    #[props(default)] preserve_name: bool,
    #[props(default)] navigate_on_click: bool,
) -> Element {
    let has_other_option = crumb
        .options
        .iter()
        .any(|option| option.intent.is_some() && option.intent != crumb.entry.intent);
    let direct = !has_other_option
        && crumb.tabs.is_empty()
        && crumb.on_more.is_none()
        && (crumb.on_open.is_none() || (!crumb.pending && !crumb.options.is_empty()));
    let direct_id = id.clone();
    use_effect(use_reactive!(|(direct, direct_id)| {
        if direct && open.peek().as_ref() == Some(&direct_id) {
            open.set(None);
        }
    }));
    if direct {
        let intent = (!crumb.active)
            .then(|| crumb.entry.intent.clone())
            .flatten();
        let onclick = intent.map(|intent| {
            EventHandler::new(move |_| {
                open.set(None);
                let _ = send(&PageAddressRequest {
                    owner: requests.owner,
                    revision: requests.revision,
                    url: requests.url.to_string(),
                    intent: intent.clone(),
                });
            })
        });
        return rsx! { BreadcrumbItem {
            label: String::from(AddressLabel(&crumb.entry)), title: crumb.entry.title.clone(), active: crumb.active, onclick,
            leading: rsx! { if !preserve_name || crumb.active { AddressIcon { entry: crumb.entry.clone() } } },
        } };
    }
    let active = open.read().as_ref() == Some(&id);
    let open_mode = DropdownOpenMode::Hover;
    let open_id = id.clone();
    let on_open = crumb.on_open.clone();
    let open_requests = requests.clone();
    let more_requests = requests.clone();
    let more = crumb.on_more.clone();
    let on_primary = if navigate_on_click {
        let intent = crumb.entry.intent.clone();
        let navigation = requests.clone();
        intent.map(|intent| {
            EventHandler::new(move |()| {
                open.set(None);
                let _ = send(&PageAddressRequest {
                    owner: navigation.owner,
                    revision: navigation.revision,
                    url: navigation.url.to_string(),
                    intent: intent.clone(),
                });
            })
        })
    } else {
        None
    };
    let terminal_directory = matches!(
        &crumb.on_open,
        Some(AddressIntent::TerminalDirectories { .. })
    );
    rsx! {
        BreadcrumbDropdown {
            open_mode,
            on_primary,
            label: String::from(AddressLabel(&crumb.entry)), title: crumb.entry.title.clone(), open: active, active: crumb.active, truncate: !preserve_name,
            on_open_change: move |active| {
                if active {
                    open.set(Some(open_id.clone()));
                    if let Some(intent) = &on_open { let _ = send(&PageAddressRequest { owner: open_requests.owner, revision: open_requests.revision, url: open_requests.url.to_string(), intent: intent.clone() }); }
                } else if open.peek().as_ref() == Some(&open_id) { open.set(None); }
            },
            leading: rsx! { if !preserve_name || crumb.active { AddressIcon { entry: crumb.entry.clone() } } },
            if !crumb.tabs.is_empty() {
                div { class: "flex gap-1 p-1",
                    for tab in crumb.tabs {
                        {
                            let requests = requests.clone();
                            let intent = tab.intent.clone();
                            let selected = intent == crumb.selected_tab;
                            rsx! { button {
                                r#type: "button", class: if selected { "rounded-md bg-surface-active px-2 py-1 text-xs text-foreground" } else { "rounded-md px-2 py-1 text-xs text-muted-foreground hover:bg-surface-subtle hover:text-foreground" },
                                onclick: move |_| { if let Some(intent) = &intent { let _ = send(&PageAddressRequest { owner: requests.owner, revision: requests.revision, url: requests.url.to_string(), intent: intent.clone() }); } },
                                {String::from(AddressLabel(&tab))}
                            } }
                        }
                    }
                }
            }
            div { class: "flex max-h-72 flex-col gap-0.5 overflow-y-auto",
                onscroll: move |event: Event<ScrollData>| {
                    if !crumb.pending
                        && PreloadDecision::from((ScrollPreload::LIST, event.data().as_ref())).0
                        && let Some(intent) = &more
                    {
                        let _ = send(&PageAddressRequest { owner: more_requests.owner, revision: more_requests.revision, url: more_requests.url.to_string(), intent: intent.clone() });
                    }
                },
            if crumb.pending {
                div { class: "space-y-2 px-3 py-2", for index in 0..3 { div { key: "{index}", class: "h-3 w-32 animate-pulse rounded bg-surface-active" } } }
            } else if crumb.options.is_empty() {
                div { class: "px-3 py-2 text-muted-foreground", {translate("editor-breadcrumb-empty")} }
            }
            for entry in crumb.options {
                {
                    let requests = requests.clone();
                    let intent = entry.intent.clone();
                    let title = if terminal_directory && intent.is_none() {
                        translate("terminal-directory-input-pending")
                    } else {
                        entry.title.clone()
                    };
                    rsx! { DropdownOption {
                        title,
                        key: "{entry.identity}-{entry.path}-{entry.intent:?}",
                        label: String::from(AddressLabel(&entry)), selected: intent.is_some() && entry.intent == crumb.entry.intent,
                        disabled: intent.is_none(),
                        onclick: move |_| { open.set(None); if let Some(intent) = &intent { let _ = send(&PageAddressRequest { owner: requests.owner, revision: requests.revision, url: requests.url.to_string(), intent: intent.clone() }); } },
                        leading: rsx! { AddressIcon { entry } },
                    } }
                }
            }
            }
        }
    }
}

#[component]
fn AddressIcon(entry: AddressOption) -> Element {
    if !entry.identity.is_empty() {
        return rsx! { IdentityOrb { seed: entry.identity, alt: entry.label, class: "size-4".to_string() } };
    }
    if !entry.icon_url.is_empty() {
        return rsx! { img { src: entry.icon_url, alt: entry.label, class: "size-4 shrink-0 object-contain" } };
    }
    if !entry.path.is_empty() {
        return rsx! { TypeIcon { path: entry.path, is_dir: entry.is_dir, class: "size-4 shrink-0 opacity-80" } };
    }
    if let Some(icon) = entry.icon {
        return rsx! { BuiltinIconView { icon, class: "size-4 shrink-0".to_string() } };
    }
    rsx! {}
}

struct AddressLabel<'a>(&'a AddressOption);

impl From<AddressLabel<'_>> for String {
    fn from(label: AddressLabel<'_>) -> Self {
        if label.0.label_key.is_empty() {
            label.0.label.clone()
        } else {
            translate(&label.0.label_key)
        }
    }
}

#[derive(Clone, PartialEq)]
struct AddressSender {
    owner: u64,
    revision: u64,
    url: Rc<str>,
}

impl From<&PageAddress> for AddressSender {
    fn from(address: &PageAddress) -> Self {
        Self {
            owner: address.owner,
            revision: address.revision,
            url: Rc::from(address.url.as_str()),
        }
    }
}

struct PathVisibility<'a> {
    paths: &'a [AddressCrumb],
    available: f64,
    widths: &'a HashMap<String, f64>,
}

impl PathVisibility<'_> {
    const MAX_PATHS: usize = 4;
}

impl From<&PathVisibility<'_>> for usize {
    fn from(visibility: &PathVisibility<'_>) -> Self {
        let mut hidden = visibility
            .paths
            .len()
            .saturating_sub(PathVisibility::MAX_PATHS);
        if visibility.available <= 0.0 {
            return hidden;
        }
        let mut total = if hidden > 0 { 28.0 } else { 0.0 };
        for crumb in &visibility.paths[hidden..] {
            let Some(width) = visibility.widths.get(&crumb.entry.path) else {
                return hidden;
            };
            total += width;
        }
        while hidden + 1 < visibility.paths.len() && total > visibility.available {
            if hidden == 0 {
                total += 28.0;
            }
            total -= visibility.widths[&visibility.paths[hidden].entry.path];
            hidden += 1;
        }
        hidden
    }
}

#[cfg(test)]
mod tests;
