#![allow(non_snake_case)]

use crate::{ShortcutProbeClearRequest, ShortcutProbeStatus, ShortcutStroke};
use dioxus::prelude::*;
use vmux_ui::components::badge::{Badge, BadgeSize, BadgeTone};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::primitives::{KeyHint, Row, Text};
use vmux_ui::surface::{
    SemanticTone, SurfaceBorder, SurfaceInsets, SurfaceJustify, SurfaceRole, SurfaceSize,
};

#[component]
pub(super) fn ShortcutProbeBar(
    probe_sequence: Vec<ShortcutStroke>,
    probe_status: ShortcutProbeStatus,
) -> Element {
    rsx! {
        Row {
            id: Some("shortcuts-probe-bar".to_string()),
            width: SurfaceSize::Fill,
            role: SurfaceRole::Surface,
            border: SurfaceBorder::Single,
            padding: SurfaceInsets::from((1, 0)),
            gap: 1,
            justify: SurfaceJustify::SpaceBetween,
            class: "min-h-12 rounded-lg px-3 py-2".to_string(),
            Row {
                gap: 1,
                Text {
                    text: translate("shortcuts-try-title"),
                    tone: SemanticTone::Muted,
                    bold: true,
                    class: "text-xs".to_string(),
                }
                if probe_sequence.is_empty() {
                    Text {
                        text: translate("shortcuts-try-hint"),
                        tone: SemanticTone::Muted,
                        dim: true,
                    }
                } else {
                    ShortcutSequence { strokes: probe_sequence.clone() }
                    ShortcutProbeLabel { status: probe_status }
                }
            }
            if !probe_sequence.is_empty() {
                Button {
                    id: "shortcuts-probe-clear",
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Xs,
                    on_press: move |()| {
                        let _ = send(&ShortcutProbeClearRequest);
                    },
                    {translate("shortcuts-clear")}
                }
            }
        }
    }
}

#[component]
fn ShortcutProbeLabel(status: ShortcutProbeStatus) -> Element {
    let (label, tone) = match status {
        ShortcutProbeStatus::Idle => (translate("shortcuts-try-hint"), SemanticTone::Muted),
        ShortcutProbeStatus::Pending => (translate("shortcuts-waiting"), SemanticTone::Muted),
        ShortcutProbeStatus::Match(names) => {
            let commands = names.join(", ");
            (
                translate_with(
                    "shortcuts-triggered",
                    &[("action", TranslationValue::String(&commands))],
                ),
                SemanticTone::Success,
            )
        }
        ShortcutProbeStatus::Contextual(labels) => (labels.join(", "), SemanticTone::Info),
        ShortcutProbeStatus::Miss => (translate("shortcuts-no-match"), SemanticTone::Destructive),
    };
    rsx! {
        Text {
            text: label,
            tone,
            bold: true,
        }
    }
}

#[component]
fn ShortcutSequence(strokes: Vec<ShortcutStroke>) -> Element {
    rsx! {
        Row {
            gap: 1,
            for (stroke_index, stroke) in strokes.into_iter().enumerate() {
                if stroke_index > 0 {
                    Text {
                        text: "›".to_string(),
                        tone: SemanticTone::Muted,
                        dim: true,
                    }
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
    let mut parts = Vec::new();
    if stroke.ctrl {
        parts.push("⌃".to_string());
    }
    if stroke.alt {
        parts.push("⌥".to_string());
    }
    if stroke.shift {
        parts.push("⇧".to_string());
    }
    if stroke.super_key {
        parts.push("⌘".to_string());
    }
    parts.push(stroke.label);
    let chord = parts.join("");
    if emphasized {
        return rsx! {
            KeyHint {
                shortcut: chord,
                label: String::new(),
            }
        };
    }
    rsx! {
        Badge {
            tone: Some(BadgeTone::Neutral),
            size: BadgeSize::Xs,
            "{chord}"
        }
    }
}
