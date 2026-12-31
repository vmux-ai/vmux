use std::rc::Rc;

use dioxus::prelude::*;
use fields::RenderFields;
use vmux_api::BuiltinIcon;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_api::json::JsonValue;
use vmux_ui::components::collection_toolbar::CollectionToolbar;
use vmux_ui::components::manager::{ManagerEmpty, ManagerSidebarItem, ManagerSkeleton};
use vmux_ui::components::master_detail_shell::MasterDetailShell;
use vmux_ui::components::page_address::PageBreadcrumbs;
use vmux_ui::components::video_preview::DemoVideoPreview;
use vmux_ui::hooks::{use_theme, use_versioned_effect};
use vmux_ui::i18n::translate;
use vmux_ui::scroll::{
    ScrollIntoView, SectionNavigated, SectionNavigation, SectionSynced, use_section_navigation,
};
use vmux_ui::transport::HostEffect;

use crate::state::{SettingsRenderField, SettingsRenderItem, SettingsSection, SettingsUiState};

mod controls;
mod fields;

const SETTINGS_SCROLL_ID: &str = "settings-scroll-viewport";

#[derive(Clone, PartialEq)]
pub struct ExtraSection {
    pub id: String,
    pub title: String,
    pub icon: BuiltinIcon,
    pub body: Element,
}

#[derive(Clone, PartialEq)]
pub(super) struct SettingsCallbacks {
    pub on_set: EventHandler<(String, JsonValue)>,
    pub on_edit: EventHandler<(String, String)>,
    pub on_reset: EventHandler<String>,
    pub on_check_updates: Option<EventHandler<()>>,
}

#[derive(Clone, PartialEq)]
struct SettingsRenderCatalog {
    fields: Rc<Vec<SettingsRenderField>>,
    items: Rc<Vec<SettingsRenderItem>>,
}

#[component]
pub fn SettingsView(
    state: SettingsUiState,
    #[props(default)] fragment: String,
    #[props(default)] extra_sections: Vec<ExtraSection>,
    on_filter: EventHandler<String>,
    on_set: EventHandler<(String, JsonValue)>,
    on_edit: EventHandler<(String, String)>,
    on_reset: EventHandler<String>,
    #[props(default)] on_check_updates: Option<EventHandler<()>>,
) -> Element {
    use_theme();
    let SettingsUiState {
        query,
        sections,
        fields,
        items,
    } = state;
    let callbacks = SettingsCallbacks {
        on_set,
        on_edit,
        on_reset,
        on_check_updates,
    };
    let catalog = SettingsRenderCatalog {
        fields: Rc::new(fields),
        items: Rc::new(items),
    };
    let mut section_entries = sections
        .iter()
        .map(|section| {
            let icon = match section.id.as_str() {
                "appearance" => BuiltinIcon::Sparkles,
                "layout" => BuiltinIcon::Layers,
                "agent" => BuiltinIcon::Brain,
                "shortcuts" => BuiltinIcon::Keyboard,
                "terminal" => BuiltinIcon::Terminal,
                "browser" => BuiltinIcon::Globe,
                "editor" => BuiltinIcon::Code,
                "recording" => BuiltinIcon::Activity,
                "spaces" => BuiltinIcon::Planet,
                "labs" => BuiltinIcon::Puzzle,
                _ => BuiltinIcon::Settings,
            };
            (section.id.clone(), section.title.clone(), icon)
        })
        .collect::<Vec<_>>();
    for extra in &extra_sections {
        section_entries.push((extra.id.clone(), extra.title.clone(), extra.icon));
    }
    let current_ids: Vec<String> = section_entries
        .iter()
        .map(|(id, _, _)| id.clone())
        .collect();
    let (navigation, measure) = use_settings_section_navigation(current_ids, fragment);
    let active_section = navigation.active;

    let current_section = section_entries
        .iter()
        .find(|(id, _, _)| *id == active_section())
        .or_else(|| section_entries.first())
        .cloned();
    let section_options = section_entries
        .iter()
        .map(|(id, title, icon)| AddressOption {
            label: title.clone(),
            icon: Some(*icon),
            intent: Some(AddressIntent::Section { id: id.clone() }),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let mut address = PageAddress::default();
    if let Some((id, title, icon)) = current_section {
        address.fixed.push(AddressCrumb {
            entry: AddressOption {
                label: title,
                icon: Some(icon),
                intent: Some(AddressIntent::Section { id }),
                ..Default::default()
            },
            options: section_options,
            active: true,
            ..Default::default()
        });
    }
    let has_extra = !extra_sections.is_empty();
    let base_index = sections.len();
    rsx! {
        div { class: "flex h-full min-h-0 flex-col bg-background text-foreground",
            PageBreadcrumbs {
                state: address,
                onintent: move |intent| {
                    if let AddressIntent::Section { id } = intent {
                        let _ = SectionNavigated::from((navigation, id.clone(), id, true));
                    }
                },
            }
            MasterDetailShell {
                sidebar_width: 240,
                mobile_detail_active: true,
                header: Some(rsx! {
                    CollectionToolbar {
                        search_query: query.clone(),
                        search_placeholder: translate("command-search"),
                        on_search_change: on_filter,
                        visible_count: Some(section_entries.len()),
                        total_count: Some(section_entries.len()),
                        class: "border-b-0 bg-transparent".to_string(),
                    }
                }),
                sidebar: rsx! {
                    nav { class: "flex flex-col gap-0.5 px-2 py-3",
                        for (id, title, icon) in &section_entries {
                            ManagerSidebarItem {
                                key: "{id}",
                                label: title.clone(),
                                selected: *id == active_section(),
                                count: 0,
                                show_count: false,
                                text_class: "text-sm".to_string(),
                                builtin_icon: Some(*icon),
                                onclick: {
                                    let id = id.clone();
                                    move |_| {
                                        let _ = SectionNavigated::from((
                                            navigation,
                                            id.clone(),
                                            id.clone(),
                                            true,
                                        ));
                                    }
                                },
                            }
                        }
                    }
                },
                detail: rsx! {
                    div {
                        id: SETTINGS_SCROLL_ID,
                        class: "min-h-0 min-w-0 flex-1 overflow-y-auto",
                        onmounted: move |_| measure.call(()),
                        onscroll: move |_| measure.call(()),
                        onresize: move |_| measure.call(()),
                        div { class: "mx-auto max-w-3xl px-4 py-5 sm:px-6 sm:py-6 lg:px-10",
                            if sections.is_empty() && !has_extra {
                                if query.is_empty() {
                                    ManagerSkeleton {}
                                } else {
                                    ManagerEmpty {
                                        title: translate("common-no-results"),
                                        detail: String::new(),
                                    }
                                }
                            }
                            div { class: "mb-8 lg:hidden",
                                p { class: "text-sm text-muted-foreground",
                                    {translate("settings-stored")}
                                }
                            }
                            div { class: "flex flex-col",
                                for (index, section) in sections.into_iter().enumerate() {
                                    SectionView {
                                        key: "{section.id}",
                                        index,
                                        section,
                                        catalog: catalog.clone(),
                                        callbacks: callbacks.clone(),
                                    }
                                }
                                for (offset, extra) in extra_sections.into_iter().enumerate() {
                                    div {
                                        key: "{extra.id}",
                                        "data-vmux-extra-section-index": "{base_index + offset}",
                                        {extra.body}
                                    }
                                }
                            }
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn SectionView(
    index: usize,
    section: SettingsSection,
    catalog: SettingsRenderCatalog,
    callbacks: SettingsCallbacks,
) -> Element {
    rsx! {
        section {
            id: "{section.id}",
            class: "scroll-mt-3 py-5 first:pt-3",
            "data-vmux-scroll-section": "{index}",
            header { class: "mb-2.5 px-1",
                h2 { class: "text-[13px] font-semibold text-foreground", "{section.title}" }
                if let Some(description) = section.description {
                    p { class: "mt-0.5 text-xs leading-4 text-muted-foreground", "{description}" }
                }
            }
            if let Some(preview) = section.preview {
                DemoVideoPreview {
                    video_url: preview.video_url,
                    poster_url: preview.poster_url,
                    title: preview.title,
                    caption: preview.caption,
                    class: "mb-3".to_string(),
                }
            }
            div { class: "rounded-xl border border-border/70 bg-card/65 px-4 py-1",
                RenderFields { fields: section.fields, catalog, callbacks }
            }
        }
    }
}

fn use_settings_section_navigation(
    current_ids: Vec<String>,
    fragment: String,
) -> (SectionNavigation, Callback<()>) {
    let section_ids = use_memo(use_reactive!(|current_ids| current_ids));
    let navigation = use_section_navigation();
    let mut measuring = use_signal(|| false);
    let mut pending = use_signal(|| false);
    let measure = use_callback(move |()| {
        if *measuring.peek() {
            pending.set(true);
            return;
        }
        measuring.set(true);
        spawn(async move {
            loop {
                let ids = section_ids();
                let section = ScrollIntoView(SETTINGS_SCROLL_ID).await;
                if section_ids() == ids
                    && let Some(index) = section
                    && let Some(id) = ids.get(index as usize)
                {
                    let _ = SectionNavigated::from((navigation, id.clone(), id.clone(), false));
                }
                if *pending.peek() {
                    pending.set(false);
                    continue;
                }
                measuring.set(false);
                break;
            }
        });
    });
    use_effect(use_reactive!(|fragment| {
        let ids = section_ids.read();
        if ids.contains(&fragment) {
            let _ = SectionSynced::from((navigation, fragment.as_str(), fragment.clone()));
        }
    }));
    use_versioned_effect(
        move || {
            let reveal = (navigation.reveal)();
            if reveal.target.is_empty() {
                return None;
            }
            Some((reveal.revision, (reveal.target, reveal.behavior)))
        },
        move |(target, behavior)| {
            let _ = bool::from(HostEffect::ScrollSection {
                container: SETTINGS_SCROLL_ID.into(),
                element: target,
                behavior,
            });
        },
    );
    use_effect(move || {
        section_ids.read();
        measure.call(());
    });
    (navigation, measure)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{Mutation, ScopeId, VirtualDom};
    use dioxus::html::{self, EventData, SerializedScrollData};
    use rkyv::rancor;
    use std::cell::{Cell, RefCell};
    use std::future::{self, Future};
    use std::pin;
    use std::task;
    use vmux_api::BinEvent;
    use vmux_api::address::PageAddressPublish;
    use vmux_api::page_location::PageLocationRequest;
    use vmux_ui::transport::{HostBinding, HostEffect, HostMeasurement, PageHost};

    #[derive(Default)]
    struct SettingsHost {
        section: Cell<u32>,
        locations: RefCell<Vec<String>>,
        addresses: RefCell<Vec<PageAddress>>,
        scrolls: RefCell<Vec<String>>,
    }

    impl SettingsHost {
        fn binding(self: &Rc<Self>) -> HostBinding {
            let send_host = Rc::clone(self);
            let measure_host = Rc::clone(self);
            let effect_host = Rc::clone(self);
            HostBinding::from(PageHost {
                send: Box::new(move |id, bytes| {
                    if id == PageLocationRequest::id() {
                        let request =
                            rkyv::from_bytes::<PageLocationRequest, rancor::Error>(bytes).unwrap();
                        send_host.locations.borrow_mut().push(request.fragment);
                    } else if id == PageAddressPublish::id() {
                        let request =
                            rkyv::from_bytes::<PageAddressPublish, rancor::Error>(bytes).unwrap();
                        send_host.addresses.borrow_mut().push(request.address);
                    }
                    Ok(())
                }),
                measure: Some(Box::new(move |query| match query {
                    HostMeasurement::SectionAtTop { .. } => {
                        Box::pin(future::ready(Some(measure_host.section.get())))
                    }
                    _ => Box::pin(future::ready(None)),
                })),
                effect: Some(Box::new(move |effect| {
                    if let HostEffect::ScrollSection { element, .. } = effect {
                        effect_host.scrolls.borrow_mut().push(element);
                    }
                })),
                ..PageHost::default()
            })
        }

        fn settle(dom: &mut VirtualDom) {
            for _ in 0..8 {
                let mut context = task::Context::from_waker(task::Waker::noop());
                let _ = pin::pin!(dom.wait_for_work()).poll(&mut context);
                dom.render_immediate_to_vec();
            }
        }
    }

    #[component]
    fn Harness() -> Element {
        let state = use_context::<Signal<SettingsUiState>>();
        let fragment = use_context::<Signal<String>>();
        rsx! {
            SettingsView {
                state: state(),
                fragment: fragment(),
                on_filter: move |_| {},
                on_set: move |_| {},
                on_edit: move |_| {},
                on_reset: move |_| {},
            }
        }
    }

    #[test]
    fn scrolling_settings_updates_the_breadcrumb_and_location_without_replaying_scroll() {
        html::set_event_converter(Box::new(html::SerializedHtmlEventConverter));
        let host = Rc::new(SettingsHost::default());
        let mut dom = VirtualDom::new(Harness);
        dom.provide_root_context(host.binding());
        let (mut state_sig, mut frag_sig) = dom.in_scope(ScopeId::ROOT, || {
            let s = provide_context(Signal::new(SettingsUiState::default()));
            let f = provide_context(Signal::new(String::new()));
            (s, f)
        });
        let scroll = dom
            .rebuild_to_vec()
            .edits
            .into_iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if name == "scroll" => Some(id),
                _ => None,
            })
            .unwrap();
        SettingsHost::settle(&mut dom);
        let mut state = SettingsUiState::default();
        for (id, title) in [
            ("general", "General"),
            ("appearance", "Appearance"),
            ("spaces", "Spaces"),
        ] {
            state.sections.push(SettingsSection {
                id: id.to_string(),
                title: title.to_string(),
                description: None,
                preview: None,
                search_text: title.to_string(),
                fields: Vec::new(),
            });
        }
        dom.in_scope(ScopeId::ROOT, || state_sig.set(state));
        SettingsHost::settle(&mut dom);
        host.locations.borrow_mut().clear();
        host.section.set(2);
        let event = EventData::Scroll(SerializedScrollData {
            scroll_top: 600.0,
            scroll_left: 0.0,
            scroll_width: 800,
            scroll_height: 1200,
            client_width: 800,
            client_height: 400,
        });
        dom.runtime()
            .handle_event("scroll", Event::new(event.into_any(), false), scroll);
        SettingsHost::settle(&mut dom);
        assert_eq!(host.locations.borrow().as_slice(), ["spaces"]);
        assert_eq!(
            host.addresses.borrow().last().unwrap().fixed[0].entry.label,
            "Spaces"
        );
        dom.in_scope(ScopeId::ROOT, || frag_sig.set("spaces".to_string()));
        SettingsHost::settle(&mut dom);
        assert!(host.scrolls.borrow().is_empty());
    }

    #[test]
    fn unmatched_settings_search_keeps_the_input_and_recovers_when_cleared() {
        let host = Rc::new(SettingsHost::default());
        let mut dom = VirtualDom::new(Harness);
        dom.provide_root_context(host.binding());
        let mut state_sig = dom.in_scope(ScopeId::ROOT, || {
            let s = provide_context(Signal::new(SettingsUiState::default()));
            provide_context(Signal::new(String::new()));
            s
        });
        dom.rebuild_to_vec();
        SettingsHost::settle(&mut dom);
        let mut populated = SettingsUiState::default();
        populated.sections.push(SettingsSection {
            id: "general".to_string(),
            title: "General".to_string(),
            description: None,
            preview: None,
            search_text: "General".to_string(),
            fields: Vec::new(),
        });
        let unmatched = SettingsUiState {
            query: "unmatched settings".to_string(),
            ..Default::default()
        };
        for (state, visible) in [
            (populated.clone(), "General".to_string()),
            (unmatched, translate("common-no-results")),
            (populated, "General".to_string()),
        ] {
            let query = state.query.clone();
            dom.in_scope(ScopeId::ROOT, || state_sig.set(state));
            SettingsHost::settle(&mut dom);
            let html = dioxus_ssr::render(&dom);
            assert!(html.contains("data-vmux-master-detail"));
            assert!(html.contains("data-vmux-collection-toolbar"));
            assert_eq!(html.matches("type=\"search\"").count(), 1);
            assert!(html.contains(&format!("value=\"{query}\"")));
            assert!(html.contains(&visible));
        }
    }
}
