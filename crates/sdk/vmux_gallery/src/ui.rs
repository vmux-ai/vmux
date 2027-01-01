#![allow(non_snake_case)]

pub use callbacks::Callbacks;
use controls::StoryControls;
use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::address::PageAddress;
use vmux_ui::components::manager::{
    ManagerPage, ManagerSearch, ManagerSearchRow, ManagerSidebarItem, WorkspaceLayout,
};
use vmux_ui::components::page::PageContent;
use vmux_ui::hooks::use_theme;
use vmux_ui::i18n::translate;

use crate::{RegisteredStory, Snapshot, Story, StoryDefinition};

mod callbacks;
mod controls;
pub(crate) mod icons;
pub(crate) mod previews;

#[component]
pub fn Page(
    state: Snapshot,
    #[props(default)] header_prefix: Option<Element>,
    #[props(default)] address: PageAddress,
    #[props(default)] favicon_base_url: String,
    #[props(default)] error: Option<String>,
    #[props(default)] callbacks: Callbacks,
) -> Element {
    use_theme();
    use_context_provider(move || callbacks);
    let catalog = use_hook(|| {
        Story::ALL
            .into_iter()
            .map(|story| (story, StoryDefinition::from(story)))
            .collect::<Vec<_>>()
    });
    let current = state;
    let current_def = &catalog[current.story as usize].1;
    let current_components = current_def.components.join(" · ");
    let query = current.sidebar_filter.to_ascii_lowercase();
    rsx! {
        document::Title { "{current_def.title}" }
        ManagerPage {
            if let Some(prefix) = header_prefix {
                {prefix}
            }
            WorkspaceLayout {
                resizable: true,
                search: rsx! { ManagerSearchRow {
                    ManagerSearch {
                        value: current.sidebar_filter.clone(), placeholder: translate("gallery-search"),
                        onsearch: move |filter| {
                            callbacks.on_sidebar_filter.call(filter);
                        },
                    }
                } },
                sidebar: rsx! {
                    nav { class: "flex flex-col gap-3 pb-3",
                        for &category in Story::CATEGORIES {
                            {
                                let mut stories = Vec::new();
                                for (story, def) in &catalog {
                                    let story = *story;
                                    let label = if story == Story::Icon { translate("gallery-all-icons") } else { def.title.clone() };
                                    let components = def.components.join(" · ");
                                    if def.category == category && (components.to_ascii_lowercase().contains(&query) || label.to_ascii_lowercase().contains(&query) || translate(category).to_ascii_lowercase().contains(&query)) {
                                        stories.push((story, def.id.clone(), label));
                                    }
                                }
                                rsx! {
                                    if !stories.is_empty() {
                                        details { key: "{category}", class: "group", open: true,
                                            summary { class: "flex cursor-pointer list-none items-center gap-1.5 px-2 py-1.5 text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70 [&::-webkit-details-marker]:hidden",
                                                span { class: "inline-block text-[8px] transition-transform group-open:rotate-90", "›" }
                                                {translate(category)}
                                                span { class: "ml-auto font-mono text-[9px] tabular-nums text-muted-foreground/40", "{stories.len()}" }
                                            }
                                            div { class: "flex flex-col gap-0.5",
                                                for (story, slug, label) in stories {
                                                    ManagerSidebarItem {
                                                        key: "{slug}",
                                                        label,
                                                        count: 0, show_count: false,
                                                        selected: story == current.story,
                                                        onclick: move |event| {
                                                            callbacks.on_navigate.call((slug.clone(), event));
                                                        },
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                PageContent { content_class: "@container/gallery mx-auto w-full max-w-6xl",
                    header { class: "mb-6 space-y-2",
                        p { class: "text-[10px] font-medium uppercase tracking-wider text-muted-foreground/60", {translate(&current_def.category)} }
                        h1 { class: "text-xl font-medium tracking-tight", if current.story == Story::Icon { {translate("gallery-all-icons")} } else { "{current_def.title}" } }
                        p { class: "font-mono text-[11px] leading-5 text-muted-foreground/60", {current_components} }
                    }
                    div { class: if current.story == Story::Icon { "grid gap-6" } else { "grid items-start gap-6 @3xl/gallery:grid-cols-[minmax(0,1fr)_16rem]" },
                        main { class: "min-w-0 space-y-4",
                            if current.story != Story::Icon {
                                div { class: "flex items-center justify-between text-xs text-muted-foreground",
                                    span { {translate("gallery-preview")} }
                                    span { class: "text-[10px]", {translate("gallery-description")} }
                                }
                            }
                            section { class: if current.story == Story::Icon { "min-w-0" } else { "min-w-0 rounded-xl bg-foreground/[0.025] p-5" },
                                aria_label: translate("gallery-preview"),
                                div { class: "w-full min-w-0",
                                    RegisteredStory {
                                        key: "{current.revision}",
                                        state: current.clone(),
                                        address: address.clone(),
                                        favicon_base_url: favicon_base_url.clone(),
                                    }
                                }
                            }
                            details { class: "rounded-lg bg-foreground/[0.015] px-3 py-2 text-xs text-muted-foreground",
                                summary { class: "flex cursor-pointer items-center justify-between gap-3 font-medium",
                                    {translate("gallery-events")}
                                    span { class: "font-mono text-[10px] font-normal tabular-nums", "{current.interaction_count}" }
                                }
                                div { class: "space-y-3 pt-3",
                                    p { class: "text-[11px]", {translate("gallery-events-description")} }
                                    if let Some(error) = error {
                                        pre { role: "alert", class: "whitespace-pre-wrap text-destructive", "{error}" }
                                    }
                                    output { class: "block overflow-x-auto rounded-md bg-foreground/[0.035] p-3 font-mono text-[11px]", aria_live: "polite",
                                        if current.interaction_count == 0 { {translate("gallery-no-events")} }
                                        else { "#{current.interaction_count} {current.last_event}" }
                                    }
                                    pre { class: "overflow-x-auto whitespace-pre-wrap font-mono text-[10px] leading-5",
                                        "disabled: {current.disabled}\nchecked: {current.checked}\ntext: {current.text:?}\nchoice: {current.choice:?}\nmenu: {current.menu:?}\nagent: {current.agent:?}\nmodel: {current.model:?}\neffort: {current.effort:?}\npermission: {current.permission:?}\nproject: {current.project:?}\nbranch: {current.branch:?}\nrunning: {current.running}\nsubmitted: {current.submitted:?}"
                                    }
                                }
                            }
                        }
                        if current.story != Story::Icon {
                            aside { class: "min-w-0 @3xl/gallery:sticky @3xl/gallery:top-0", StoryControls { state: current.clone() } }
                        }
                    }
                }
            }
        }
    }
}
