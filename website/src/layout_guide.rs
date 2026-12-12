use dioxus::prelude::*;

use crate::feature_catalog::FeatureItem;
use crate::i18n::{t, t_or};
use crate::lightbox::ExpandVideoButton;
use crate::live_components::MultiWindowStage;
use crate::mdx::render::InlineText;
use crate::site::TryInVmuxButton;
use crate::video_hooks::seek_to;
use crate::video_player::format_timecode;

struct LayerAction {
    label_key: &'static str,
    keys: &'static [&'static str],
    desc_key: &'static str,
}

const WINDOW_ACTIONS: &[LayerAction] = &[
    LayerAction {
        label_key: "lg-win-new-label",
        keys: &["⌘⇧N"],
        desc_key: "lg-win-new-desc",
    },
    LayerAction {
        label_key: "lg-win-share-label",
        keys: &[],
        desc_key: "lg-win-share-desc",
    },
    LayerAction {
        label_key: "lg-win-ctrl-label",
        keys: &["⌘M", "⌃⌘F", "⌘⇧W"],
        desc_key: "lg-win-ctrl-desc",
    },
];

const SPACE_ACTIONS: &[LayerAction] = &[
    LayerAction {
        label_key: "lg-space-see-label",
        keys: &["Ctrl+B s"],
        desc_key: "lg-space-see-desc",
    },
    LayerAction {
        label_key: "lg-space-switch-label",
        keys: &["↑/↓", "Enter"],
        desc_key: "lg-space-switch-desc",
    },
    LayerAction {
        label_key: "lg-space-create-label",
        keys: &["+ Add"],
        desc_key: "lg-space-create-desc",
    },
    LayerAction {
        label_key: "lg-space-rename-label",
        keys: &[],
        desc_key: "lg-space-rename-desc",
    },
    LayerAction {
        label_key: "lg-space-manage-label",
        keys: &["Delete"],
        desc_key: "lg-space-manage-desc",
    },
];

const TAB_ACTIONS: &[LayerAction] = &[
    LayerAction {
        label_key: "lg-tab-new-label",
        keys: &["⌘T", "Ctrl+B c"],
        desc_key: "lg-tab-new-desc",
    },
    LayerAction {
        label_key: "lg-tab-switch-label",
        keys: &["⌘1–9", "⌘⇧[/]"],
        desc_key: "lg-tab-switch-desc",
    },
    LayerAction {
        label_key: "lg-tab-close-label",
        keys: &["Ctrl+B &"],
        desc_key: "lg-tab-close-desc",
    },
];

const PANE_ACTIONS: &[LayerAction] = &[
    LayerAction {
        label_key: "lg-pane-split-label",
        keys: &["Ctrl+B %", "Ctrl+B \""],
        desc_key: "lg-pane-split-desc",
    },
    LayerAction {
        label_key: "lg-pane-focus-label",
        keys: &["Ctrl+B h/j/k/l", "Ctrl+B z"],
        desc_key: "lg-pane-focus-desc",
    },
    LayerAction {
        label_key: "lg-pane-arrange-label",
        keys: &["Ctrl+B =", "Ctrl+B x"],
        desc_key: "lg-pane-arrange-desc",
    },
];

const STACK_ACTIONS: &[LayerAction] = &[
    LayerAction {
        label_key: "lg-stack-new-label",
        keys: &["⌘N"],
        desc_key: "lg-stack-new-desc",
    },
    LayerAction {
        label_key: "lg-stack-cycle-label",
        keys: &["⌘⇧J/K", "Ctrl+B </>"],
        desc_key: "lg-stack-cycle-desc",
    },
    LayerAction {
        label_key: "lg-stack-close-label",
        keys: &["⌘W", "⌘⇧T"],
        desc_key: "lg-stack-close-desc",
    },
];

const SIDE_SHEET_ACTIONS: &[LayerAction] = &[
    LayerAction {
        label_key: "lg-sheet-toggle-label",
        keys: &["⌘⇧S"],
        desc_key: "lg-sheet-toggle-desc",
    },
    LayerAction {
        label_key: "lg-sheet-space-label",
        keys: &["Ctrl+B s"],
        desc_key: "lg-sheet-space-desc",
    },
    LayerAction {
        label_key: "lg-sheet-stacks-label",
        keys: &["⌘⇧J/K"],
        desc_key: "lg-sheet-stacks-desc",
    },
];

const LAYER_SETS: &[&[LayerAction]] = &[
    WINDOW_ACTIONS,
    SPACE_ACTIONS,
    TAB_ACTIONS,
    PANE_ACTIONS,
    STACK_ACTIONS,
    SIDE_SHEET_ACTIONS,
];

#[component]
pub fn LayoutLayerGuide(active_step: usize) -> Element {
    let idx = active_step.min(LAYER_SETS.len().saturating_sub(1));
    let actions = LAYER_SETS[idx];
    let try_url = if idx == 1 {
        Some("vmux://spaces/".to_string())
    } else {
        None
    };

    rsx! {
        div { class: "group/try mt-3 overflow-hidden rounded-xl border border-border bg-surface/50",
            if let Some(url) = try_url {
                div { class: "flex flex-wrap items-center justify-between gap-2 border-b border-border bg-surface/70 px-4 py-2.5",
                    span { class: "font-mono text-[11px] text-text-muted", "vmux://spaces/" }
                    TryInVmuxButton { url }
                }
            }
            dl { class: "divide-y divide-border/70",
                for action in actions {
                    div { class: "grid gap-1.5 px-4 py-3 sm:grid-cols-[12.5rem_minmax(0,1fr)] sm:items-baseline sm:gap-4",
                        dt { class: "flex flex-wrap items-center gap-1.5 text-xs font-medium text-text",
                            span { "{t(action.label_key)}" }
                            for key in action.keys {
                                kbd { class: "rounded border border-border bg-code-bg px-1.5 py-0.5 font-mono text-[10px] font-normal text-text-faint",
                                    "{key}"
                                }
                            }
                        }
                        dd { class: "text-xs leading-relaxed text-text-muted",
                            InlineText { text: t(action.desc_key).to_string() }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn FeatureChapterVideo(
    item: &'static FeatureItem,
    video_id: String,
    src: String,
    poster: String,
    alt: String,
    stage_tone: &'static str,
    starts: Vec<f64>,
    shortcuts: Vec<&'static str>,
    mut active_step: Signal<usize>,
    mut step_progress: Signal<f64>,
) -> Element {
    let current = active_step().min(item.steps.len().saturating_sub(1));
    let show_multi_window = item.slug == "layout" && current == 0;
    let click_video_id = video_id.clone();

    rsx! {
        div { class: "grid gap-6 lg:grid-cols-[minmax(0,1fr)_18.5rem] lg:items-start",
            div { class: "{stage_tone} relative",
                if show_multi_window {
                    MultiWindowStage {}
                }
                div {
                    class: if show_multi_window {
                        "media-window pointer-events-none invisible absolute inset-0"
                    } else {
                        "media-window group relative"
                    },
                    video {
                        id: "{video_id}",
                        class: "block h-full w-full cursor-pointer object-cover",
                        src: "{src}",
                        poster: "{poster}",
                        autoplay: true,
                        muted: true,
                        r#loop: true,
                        playsinline: true,
                        preload: "metadata",
                        aria_label: "{alt}",
                        onclick: move |_| crate::video_hooks::toggle_play(&click_video_id),
                    }
                    if !show_multi_window {
                        ExpandVideoButton {
                            src: src.clone(),
                            poster: poster.clone(),
                            alt: alt.clone(),
                            video_id: Some(video_id.clone()),
                        }
                    }
                }
            }
            ol {
                role: "group",
                aria_label: "Chapter timeline",
                class: "m-0 flex list-none flex-col border-l border-border",
                for (idx, step) in item.steps.iter().enumerate() {
                    {
                        let start = starts.get(idx).copied().unwrap_or(0.0);
                        let fill_pct = if idx < current {
                            100.0
                        } else if idx == current {
                            (step_progress() * 100.0).clamp(0.0, 100.0)
                        } else {
                            0.0
                        };
                        let shortcut = shortcuts.get(idx).copied().unwrap_or("");
                        let vid = video_id.clone();
                        rsx! {
                            li {
                                button {
                                    r#type: "button",
                                    aria_pressed: if idx == current { "true" } else { "false" },
                                    class: "-ml-px relative flex w-full cursor-pointer items-baseline gap-3 border-l-2 border-transparent py-2.5 pl-4 pr-2 text-left transition-colors duration-150 hover:border-border-strong focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40",
                                    onclick: move |_| {
                                        active_step.set(idx);
                                        step_progress.set(0.0);
                                        seek_to(&vid, start, true);
                                    },
                                    if idx == current {
                                        span {
                                            aria_hidden: "true",
                                            class: "pointer-events-none absolute -left-[2px] top-0 h-full w-[2px] bg-text/20",
                                        }
                                        span {
                                            aria_hidden: "true",
                                            class: "pointer-events-none absolute -left-[2px] top-0 w-[2px] bg-text will-change-[height]",
                                            style: "height: {fill_pct:.2}%",
                                        }
                                    }
                                    span { class: if idx == current { "shrink-0 font-mono text-[11px] text-text" } else { "shrink-0 font-mono text-[11px] text-text-faint" },
                                        "0{idx + 1}"
                                    }
                                    div { class: "min-w-0 flex-1",
                                        div { class: "flex items-baseline justify-between gap-2",
                                            div { class: "flex min-w-0 flex-wrap items-center gap-1.5",
                                                p { class: if idx == current { "text-sm font-medium text-text" } else { "text-sm font-medium text-text-muted" },
                                                    InlineText { text: t_or(&format!("feat-{}-s{}-head", item.slug, idx + 1), &step.head) }
                                                }
                                                if !shortcut.is_empty() {
                                                    kbd { class: "rounded border border-border bg-code-bg px-1 py-0.5 font-mono text-[10px] text-text-faint",
                                                        "{shortcut}"
                                                    }
                                                }
                                            }
                                            span { class: "shrink-0 font-mono text-[10px] text-text-faint",
                                                "{format_timecode(start)}"
                                            }
                                        }
                                        div {
                                            class: if idx == current {
                                                "grid grid-rows-[1fr] opacity-100 transition-[grid-template-rows,opacity] duration-300 ease-out"
                                            } else {
                                                "grid grid-rows-[0fr] opacity-0 transition-[grid-template-rows,opacity] duration-300 ease-out"
                                            },
                                            div { class: "overflow-hidden",
                                                p { class: "pt-1 text-xs leading-relaxed text-text-muted",
                                                    InlineText { text: t_or(&format!("feat-{}-s{}-detail", item.slug, idx + 1), &step.detail) }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
