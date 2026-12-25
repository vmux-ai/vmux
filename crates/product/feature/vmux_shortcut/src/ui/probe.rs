#![allow(non_snake_case)]

use crate::{ShortcutProbeClearRequest, ShortcutProbeStatus, ShortcutStroke};
use dioxus::prelude::*;
use vmux_api::BuiltinIcon;
use vmux_ui::components::kbd::KeySequence;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{BuiltinIconView, LineIcon, LineIconView};

#[component]
pub(super) fn ShortcutProbeBar(
    probe_sequence: Vec<ShortcutStroke>,
    probe_status: ShortcutProbeStatus,
) -> Element {
    rsx! {
        div {
            class: "mb-3 flex min-h-12 w-full items-center gap-3 rounded-lg border border-border/60 bg-card/55 px-3 py-2",
            aria_label: translate("shortcuts-try-title"),
            span { class: "flex min-w-0 items-center gap-2 text-xs font-medium text-muted-foreground",
                span { class: "flex size-6 shrink-0 items-center justify-center text-muted-foreground/80",
                    BuiltinIconView {
                        icon: BuiltinIcon::Keyboard,
                        class: "h-4 w-4".to_string(),
                    }
                }
                span { class: "hidden sm:inline", {translate("shortcuts-try-title")} }
            }
            div { class: "flex min-w-0 flex-1 items-center justify-center gap-3",
                if probe_sequence.is_empty() {
                    span { class: "truncate text-sm text-foreground/70", {translate("shortcuts-try-hint")} }
                } else {
                    ShortcutSequence { strokes: probe_sequence.clone() }
                }
                if !probe_sequence.is_empty() {
                    ShortcutProbeLabel { status: probe_status }
                }
            }
            if !probe_sequence.is_empty() {
                button {
                    r#type: "button",
                    tabindex: "-1",
                    class: "inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md border border-border/70 bg-card/80 px-2 text-[10px] font-medium text-muted-foreground transition-colors hover:border-foreground/25 hover:bg-foreground/[0.06] hover:text-foreground",
                    onpointerdown: move |event| event.prevent_default(),
                    onclick: move |event| {
                        event.stop_propagation();
                        let _ = send(&ShortcutProbeClearRequest);
                    },
                    LineIconView { icon: LineIcon::RotateCcw, class: "size-3".to_string() }
                    {translate("shortcuts-clear")}
                }
            }
        }
    }
}

#[component]
fn ShortcutProbeLabel(status: ShortcutProbeStatus) -> Element {
    let (label, tone) = match status {
        ShortcutProbeStatus::Idle => (translate("shortcuts-try-hint"), "text-muted-foreground"),
        ShortcutProbeStatus::Pending => (translate("shortcuts-waiting"), "text-muted-foreground"),
        ShortcutProbeStatus::Match(names) => {
            let commands = names.join(", ");
            (
                translate_with(
                    "shortcuts-triggered",
                    &[("action", TranslationValue::String(&commands))],
                ),
                "text-foreground",
            )
        }
        ShortcutProbeStatus::Contextual(labels) => (labels.join(", "), "text-foreground/80"),
        ShortcutProbeStatus::Miss => (translate("shortcuts-no-match"), "text-destructive"),
    };
    rsx! {
        span { class: "min-w-0 truncate text-xs font-medium {tone}", "{label}" }
    }
}

#[component]
fn ShortcutSequence(strokes: Vec<ShortcutStroke>) -> Element {
    rsx! {
        span { class: "inline-flex items-center gap-1.5",
            for (stroke_index, stroke) in strokes.into_iter().enumerate() {
                if stroke_index > 0 {
                    span { class: "text-xs text-muted-foreground/55", "›" }
                }
                ShortcutKeycaps {
                    stroke,
                    emphasized: true,
                }
            }
        }
    }
}

#[component]
pub(super) fn ShortcutKeycaps(stroke: ShortcutStroke, emphasized: bool) -> Element {
    let key_class = if emphasized {
        "min-w-6 border border-foreground/25 bg-foreground/[0.08] px-1.5 py-1 text-[11px] text-foreground shadow-[0_1px_0_var(--border)]".to_string()
    } else {
        "min-w-6 border border-border/80 bg-card px-1.5 py-1 text-[11px] text-foreground/85 shadow-[0_1px_0_var(--border)]".to_string()
    };
    let mut keycaps = Vec::new();
    if stroke.ctrl {
        keycaps.push("⌃".to_string());
    }
    if stroke.alt {
        keycaps.push("⌥".to_string());
    }
    if stroke.shift {
        keycaps.push("⇧".to_string());
    }
    if stroke.super_key {
        keycaps.push("⌘".to_string());
    }
    keycaps.push(stroke.label);
    rsx! {
        KeySequence {
            keys: keycaps,
            emphasized,
            key_class,
        }
    }
}
