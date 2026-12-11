use dioxus::prelude::*;

use crate::i18n::t;
use crate::mdx::render::InlineText;
use crate::site::TryInVmuxButton;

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

const LAYER_SETS: &[&[LayerAction]] = &[
    WINDOW_ACTIONS,
    SPACE_ACTIONS,
    TAB_ACTIONS,
    PANE_ACTIONS,
    STACK_ACTIONS,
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
