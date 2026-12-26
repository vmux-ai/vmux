use std::rc::Rc;

use crate::event::SettingsFilterRequest;
use crate::state::{
    SettingsFlagsUiState, SettingsRenderField, SettingsRenderFieldId, SettingsRenderItem,
    SettingsRenderItemId, SettingsSection, SettingsUiState,
};
use dioxus::prelude::*;
use fields::RenderFields;
use flags::FlagsSection;
use vmux_api::BuiltinIcon;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_api::page_location::PageLocationUiState;
use vmux_ui::components::collection_toolbar::CollectionToolbar;
use vmux_ui::components::manager::{ManagerEmpty, ManagerSidebarItem, ManagerSkeleton};
use vmux_ui::components::master_detail_shell::MasterDetailShell;
use vmux_ui::components::page_address::PageBreadcrumbs;
use vmux_ui::components::video_preview::DemoVideoPreview;
use vmux_ui::hooks::{send, use_theme, use_ui_state, use_versioned_effect};
use vmux_ui::i18n::translate;
use vmux_ui::scroll::{ScrollIntoView, SectionNavigation};

mod controls;
mod fields;
mod flags;

const SETTINGS_SCROLL_ID: &str = "settings-scroll-viewport";

#[cfg(feature = "host")]
#[vmux_page::page(
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_api::page_location::PageLocationUiState, vmux_ui::theme::ThemeUiState, crate::state::SettingsUiState, crate::state::SettingsFlagsUiState]
)]
pub(crate) struct SettingsPage;

#[derive(Clone, PartialEq)]
struct SettingsRenderCatalog {
    fields: Rc<Vec<SettingsRenderField>>,
    items: Rc<Vec<SettingsRenderItem>>,
}

impl SettingsRenderCatalog {
    fn section_icon(id: &str) -> BuiltinIcon {
        match id {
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
        }
    }

    fn field(&self, id: SettingsRenderFieldId) -> Option<SettingsRenderField> {
        self.fields.get(id.0 as usize).cloned()
    }

    fn item(&self, id: SettingsRenderItemId) -> Option<SettingsRenderItem> {
        self.items.get(id.0 as usize).cloned()
    }
}

#[component]
pub fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<SettingsUiState>().state;
    let flags_signal = use_ui_state::<SettingsFlagsUiState>().state;
    let SettingsUiState {
        query,
        sections,
        fields,
        items,
    } = state();
    let flags_state = flags_signal();
    let top_query = query.trim().to_ascii_lowercase();
    let flags_title = translate("settings-flags-title");
    let flags_matches_top_query = top_query.is_empty()
        || flags_title.to_ascii_lowercase().contains(&top_query)
        || flags_state.rows.iter().any(|row| {
            row.key.to_ascii_lowercase().contains(&top_query)
                || row.description.to_ascii_lowercase().contains(&top_query)
                || row.owner.to_ascii_lowercase().contains(&top_query)
        });
    let show_flags =
        (flags_state.total_count > 0 || !flags_state.rows.is_empty()) && flags_matches_top_query;
    let navigation = SettingsSectionNavigation::use_state(state, flags_signal);
    let active_section = navigation.navigation.active;

    let catalog = SettingsRenderCatalog {
        fields: Rc::new(fields),
        items: Rc::new(items),
    };
    let mut section_entries = sections
        .iter()
        .map(|section| (section.id.clone(), section.title.clone()))
        .collect::<Vec<_>>();
    if show_flags {
        section_entries.push(("labs".to_string(), flags_title.clone()));
    }
    let current_section = section_entries
        .iter()
        .find(|(id, _)| *id == active_section())
        .or_else(|| section_entries.first())
        .cloned();
    let section_options = section_entries
        .iter()
        .map(|(id, title)| AddressOption {
            label: title.clone(),
            icon: Some(SettingsRenderCatalog::section_icon(id)),
            intent: Some(AddressIntent::Section { id: id.clone() }),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let mut address = PageAddress::default();
    if let Some((id, title)) = current_section {
        let icon = SettingsRenderCatalog::section_icon(&id);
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
    let labs_index = sections.len();
    rsx! {
        div { class: "flex h-full min-h-0 flex-col bg-background text-foreground",
            PageBreadcrumbs {
                state: address,
                onintent: move |intent| {
                    if let AddressIntent::Section { id } = intent {
                        navigation.select(id);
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
                        on_search_change: EventHandler::new(move |query| {
                            let _ = send(&SettingsFilterRequest { query });
                        }),
                        visible_count: Some(section_entries.len()),
                        total_count: Some(section_entries.len()),
                        class: "border-b-0 bg-transparent".to_string(),
                    }
                }),
                sidebar: rsx! {
                    nav { class: "flex flex-col gap-0.5 px-2 py-3",
                        for (id, title) in &section_entries {
                            ManagerSidebarItem {
                                key: "{id}",
                                label: title.clone(),
                                selected: *id == active_section(),
                                count: 0,
                                show_count: false,
                                text_class: "text-sm".to_string(),
                                builtin_icon: Some(SettingsRenderCatalog::section_icon(id)),
                                onclick: {
                                    let id = id.clone();
                                    move |_| navigation.select(id.clone())
                                },
                            }
                        }
                    }
                },
                detail: rsx! {
                    div {
                        id: SETTINGS_SCROLL_ID,
                        class: "min-h-0 min-w-0 flex-1 overflow-y-auto",
                        onmounted: move |_| navigation.measure(),
                        onscroll: move |_| navigation.measure(),
                        onresize: move |_| navigation.measure(),
                        div { class: "mx-auto max-w-3xl px-4 py-5 sm:px-6 sm:py-6 lg:px-10",
                            if sections.is_empty() && !show_flags {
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
                                    }
                                }
                                if show_flags {
                                    FlagsSection {
                                        index: labs_index,
                                        state: flags_state,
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
fn SectionView(index: usize, section: SettingsSection, catalog: SettingsRenderCatalog) -> Element {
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
                RenderFields { fields: section.fields, catalog }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct SettingsSectionNavigation {
    section_ids: Memo<Vec<String>>,
    navigation: SectionNavigation,
    measuring: Signal<bool>,
    pending: Signal<bool>,
}

impl SettingsSectionNavigation {
    fn use_state(state: Signal<SettingsUiState>, flags: Signal<SettingsFlagsUiState>) -> Self {
        let section_ids = use_memo(move || {
            let mut ids = Vec::new();
            for section in &state.read().sections {
                ids.push(section.id.clone());
            }
            let flags_state = flags.read();
            if flags_state.total_count > 0 || !flags_state.rows.is_empty() {
                ids.push("labs".to_string());
            }
            ids
        });
        let navigation = Self {
            section_ids,
            navigation: SectionNavigation::use_state(),
            measuring: use_signal(|| false),
            pending: use_signal(|| false),
        };
        let location = use_ui_state::<PageLocationUiState>().state;
        use_effect(move || {
            let fragment = location.read().fragment.clone();
            let ids = section_ids.read();
            if ids.contains(&fragment) {
                navigation.navigation.receive(&fragment, fragment.clone());
            }
        });
        use_versioned_effect(
            move || {
                let reveal = (navigation.navigation.reveal)();
                if reveal.target.is_empty() {
                    return None;
                }
                Some((reveal.revision, (reveal.target, reveal.behavior)))
            },
            move |(target, behavior)| {
                ScrollIntoView::section(SETTINGS_SCROLL_ID, &target, behavior);
            },
        );
        use_effect(move || {
            section_ids.read();
            navigation.measure();
        });
        navigation
    }

    fn select(self, id: String) {
        self.navigation.select(id.clone(), id);
    }

    fn measure(mut self) {
        if *self.measuring.peek() {
            self.pending.set(true);
            return;
        }
        self.measuring.set(true);
        let ids = (self.section_ids)();
        spawn(async move {
            let section = ScrollIntoView::section_at_top(SETTINGS_SCROLL_ID).await;
            self.measuring.set(false);
            if (self.section_ids)() == ids
                && let Some(index) = section
                && let Some(id) = ids.get(index as usize)
            {
                self.navigation.follow(id.clone(), id.clone());
            }
            if *self.pending.peek() {
                self.pending.set(false);
                self.measure();
            }
        });
    }
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;
    use dioxus::core::{Mutation, VirtualDom};
    use dioxus::html::{EventData, SerializedScrollData};
    use std::cell::{Cell, RefCell};
    use std::future::Future;
    use vmux_api::address::PageAddressPublish;
    use vmux_api::page_location::PageLocationRequest;
    use vmux_api::{BinEvent, UiStateFrame};
    use vmux_ui::transport::{BytesListener, HostBinding, HostEffect, HostMeasurement, PageHost};

    #[derive(Default)]
    struct SettingsHost {
        section: Cell<u32>,
        locations: RefCell<Vec<String>>,
        addresses: RefCell<Vec<PageAddress>>,
        scrolls: RefCell<Vec<String>>,
        listeners: RefCell<Vec<(String, BytesListener)>>,
    }

    impl SettingsHost {
        fn binding(self: &Rc<Self>) -> HostBinding {
            let send_host = Rc::clone(self);
            let listen_host = Rc::clone(self);
            let measure_host = Rc::clone(self);
            let effect_host = Rc::clone(self);
            HostBinding::new(PageHost {
                send: Box::new(move |id, bytes| {
                    if id == PageLocationRequest::id() {
                        let request =
                            rkyv::from_bytes::<PageLocationRequest, rkyv::rancor::Error>(bytes)
                                .unwrap();
                        send_host.locations.borrow_mut().push(request.fragment);
                    } else if id == PageAddressPublish::id() {
                        let request =
                            rkyv::from_bytes::<PageAddressPublish, rkyv::rancor::Error>(bytes)
                                .unwrap();
                        send_host.addresses.borrow_mut().push(request.address);
                    }
                    Ok(())
                }),
                listen: Box::new(move |id, listener| {
                    listen_host
                        .listeners
                        .borrow_mut()
                        .push((id.to_string(), listener));
                    Ok(())
                }),
                measure: Some(Box::new(move |query| match query {
                    HostMeasurement::SectionAtTop { .. } => {
                        Box::pin(std::future::ready(Some(measure_host.section.get())))
                    }
                    _ => Box::pin(std::future::ready(None)),
                })),
                effect: Some(Box::new(move |effect| {
                    if let HostEffect::ScrollSection { element, .. } = effect {
                        effect_host.scrolls.borrow_mut().push(element);
                    }
                })),
                ..PageHost::default()
            })
        }
        fn publish(&self, state: SettingsUiState) {
            let frame = UiStateFrame::<SettingsUiState, SettingsUiState>::Snapshot(state);
            let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&frame).unwrap();
            self.receive(SettingsUiState::id(), &bytes);
        }

        fn receive(&self, id: &str, bytes: &[u8]) {
            let mut found = false;
            for (source, listener) in self.listeners.borrow_mut().iter_mut() {
                if source == id {
                    listener(bytes);
                    found = true;
                }
            }
            assert!(found, "the page must subscribe to {id}");
        }

        fn settle(dom: &mut VirtualDom) {
            for _ in 0..8 {
                let mut context = std::task::Context::from_waker(std::task::Waker::noop());
                let _ = std::pin::pin!(dom.wait_for_work()).poll(&mut context);
                dom.render_immediate_to_vec();
            }
        }
    }

    #[test]
    fn scrolling_settings_updates_the_breadcrumb_and_location_without_replaying_scroll() {
        dioxus::html::set_event_converter(Box::new(dioxus::html::SerializedHtmlEventConverter));
        let host = Rc::new(SettingsHost::default());
        let mut dom = VirtualDom::new(Page);
        dom.provide_root_context(host.binding());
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
        let frame = UiStateFrame::<SettingsUiState, SettingsUiState>::Snapshot(state);
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&frame).unwrap();
        host.receive(SettingsUiState::id(), &bytes);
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
        let frame = UiStateFrame::<PageLocationUiState, PageLocationUiState>::Snapshot(
            PageLocationUiState {
                fragment: "spaces".to_string(),
            },
        );
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&frame).unwrap();
        host.receive(PageLocationUiState::id(), &bytes);
        SettingsHost::settle(&mut dom);
        assert!(host.scrolls.borrow().is_empty());
    }

    #[test]
    fn unmatched_settings_search_keeps_the_input_and_recovers_when_cleared() {
        let host = Rc::new(SettingsHost::default());
        let mut dom = VirtualDom::new(Page);
        dom.provide_root_context(host.binding());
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
            host.publish(state);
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
