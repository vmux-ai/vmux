use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::command_palette::{
    CommandPalette, CommandPaletteItem, PaletteNavigationIntent,
};

use crate::lightbox::ExpandableImage;

#[component]
pub fn MultiWindowStage() -> Element {
    rsx! {
        div {
            "data-multi-window-stage": "",
            class: "relative aspect-[1568/964] w-full",
            div { class: "absolute left-0 top-0 w-[74%] overflow-hidden rounded-xl shadow-[0_20px_48px_rgb(34_28_58/0.18),0_4px_14px_rgb(34_28_58/0.08),0_0_0_1px_rgb(255_255_255/0.55)]",
                ExpandableImage {
                    src: "/screenshots/layout-panes.png".to_string(),
                    alt: "Primary wide Vmux window running Pulse API Space with Code Editor and Git Review".to_string(),
                    class: "media-blur-reveal block h-auto w-full".to_string(),
                }
            }
            div { class: "absolute bottom-0 right-0 z-10 w-[52%] overflow-hidden rounded-xl shadow-[0_24px_56px_rgb(24_20_48/0.24),0_6px_18px_rgb(24_20_48/0.12),0_0_0_1px_rgb(255_255_255/0.65)]",
                ExpandableImage {
                    src: "/screenshots/feature-knowledge.png".to_string(),
                    alt: "Secondary compact Vmux window attached to an independent Knowledge Space".to_string(),
                    class: "media-blur-reveal block h-auto w-full".to_string(),
                }
            }
        }
    }
}

fn command_palette_items() -> Vec<CommandPaletteItem> {
    vec![
        CommandPaletteItem {
            id: "vmux://git/".into(),
            label: "Open Git Review".into(),
            section: "Pages".into(),
            shortcut: Some("⌘G".into()),
        },
        CommandPaletteItem {
            id: "vmux://knowledge/".into(),
            label: "Open Knowledge Notes".into(),
            section: "Pages".into(),
            shortcut: Some("⌘K".into()),
        },
        CommandPaletteItem {
            id: "vmux://terminal/".into(),
            label: "Split Persistent Terminal".into(),
            section: "Commands".into(),
            shortcut: Some("⌘T".into()),
        },
        CommandPaletteItem {
            id: "command:focus-address".into(),
            label: "Focus Address Bar".into(),
            section: "Commands".into(),
            shortcut: Some("⌘L".into()),
        },
        CommandPaletteItem {
            id: "command:open-file".into(),
            label: "Jump to Local File Path".into(),
            section: "Commands".into(),
            shortcut: Some("⌘/".into()),
        },
        CommandPaletteItem {
            id: "workflow:compare-sessions".into(),
            label: "/compare-sessions — Broadcast to 2–4 ACP providers".into(),
            section: "Workflows".into(),
            shortcut: None,
        },
        CommandPaletteItem {
            id: "workflow:note".into(),
            label: "/note — Summarize active page into Knowledge".into(),
            section: "Workflows".into(),
            shortcut: None,
        },
    ]
}

#[component]
pub(super) fn CommandBarPreview() -> Element {
    let mut query = use_signal(String::new);
    let mut section = use_signal(|| "all");
    let mut selected_index = use_signal(|| 0usize);
    let mut last_selected = use_signal(|| "vmux://git/".to_string());

    let needle = query().trim().to_ascii_lowercase();
    let filtered: Vec<CommandPaletteItem> = command_palette_items()
        .into_iter()
        .filter(|item| section() == "all" || item.section == section())
        .filter(|item| {
            needle.is_empty()
                || item.label.to_ascii_lowercase().contains(&needle)
                || item.section.to_ascii_lowercase().contains(&needle)
        })
        .collect();
    let count = filtered.len();
    let nav_items = filtered.clone();
    let select_items = filtered.clone();

    rsx! {
        div { class: "rounded-2xl border border-border bg-surface/60",
            div { class: "flex items-center justify-center px-6 py-8",
                CommandPalette {
                    open: true,
                    query: query(),
                    items: filtered,
                    selected_index: selected_index(),
                    placeholder: "Search pages, commands, or /workflows...".to_string(),
                    viewport_height: 256.0,
                    on_query_change: move |next: String| {
                        query.set(next);
                        selected_index.set(0);
                    },
                    on_select: move |id: String| {
                        if let Some(pos) = select_items.iter().position(|item| item.id == id) {
                            selected_index.set(pos);
                        }
                        last_selected.set(id);
                    },
                    on_navigate: move |intent: PaletteNavigationIntent| match intent {
                        PaletteNavigationIntent::Previous if count > 0 => {
                            let cur = selected_index().min(count - 1);
                            selected_index.set(if cur == 0 { count - 1 } else { cur - 1 });
                        }
                        PaletteNavigationIntent::Next if count > 0 => {
                            let cur = selected_index().min(count - 1);
                            selected_index.set((cur + 1) % count);
                        }
                        PaletteNavigationIntent::Confirm if count > 0 => {
                            let idx = selected_index().min(count - 1);
                            if let Some(item) = nav_items.get(idx) {
                                last_selected.set(item.id.clone());
                            }
                        }
                        PaletteNavigationIntent::Dismiss => {
                            query.set(String::new());
                            selected_index.set(0);
                        }
                        _ => {}
                    },
                }
            }

            div { class: "flex flex-wrap items-center justify-between gap-x-5 gap-y-2 border-t border-border px-5 py-3 text-xs",
                div { class: "flex flex-wrap items-center gap-4",
                    div { class: "flex items-center gap-1.5",
                        span { class: "font-mono text-[11px] text-text-faint", "scope" }
                        for scope in ["all", "Pages", "Commands", "Workflows"] {
                            Button {
                                key: "{scope}",
                                variant: if section() == scope { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                onclick: move |_| {
                                    section.set(scope);
                                    selected_index.set(0);
                                },
                                "{scope}"
                            }
                        }
                    }
                    div { class: "flex items-center gap-1.5",
                        span { class: "font-mono text-[11px] text-text-faint", "query" }
                        for (label, val) in [("clear", ""), ("git", "git"), ("/note", "/note")] {
                            Button {
                                key: "{label}",
                                variant: if query() == val { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                onclick: move |_| {
                                    query.set(val.to_string());
                                    selected_index.set(0);
                                },
                                "{label}"
                            }
                        }
                    }
                }
                span { class: "font-mono text-[11px] text-text-faint", "selected: {last_selected()}" }
            }
        }
    }
}
