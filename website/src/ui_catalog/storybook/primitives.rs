use dioxus::prelude::*;
use vmux_ui::components::badge::{Badge, BadgeSize, BadgeTone, BadgeVariant};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::switch::{Switch, SwitchSize};

use super::{PropRow, StorybookSection};

const BUTTON_PROPS: &[PropRow] = &[
    PropRow {
        name: "variant",
        ty: "ButtonVariant",
        default: "Secondary",
        description: "Primary | Secondary | Outline | Ghost | Destructive",
    },
    PropRow {
        name: "size",
        ty: "ButtonSize",
        default: "Md",
        description: "Xs | Sm | Md | Lg control height and horizontal rhythm",
    },
    PropRow {
        name: "disabled",
        ty: "bool",
        default: "false",
        description: "Disables pointer and keyboard activation with muted contrast",
    },
    PropRow {
        name: "loading",
        ty: "bool",
        default: "false",
        description: "Displays inline spinner, sets aria-busy, and blocks duplicate clicks",
    },
    PropRow {
        name: "onclick",
        ty: "EventHandler<MouseEvent>",
        default: "noop",
        description: "Emits typed intent on press",
    },
];

const BADGE_PROPS: &[PropRow] = &[
    PropRow {
        name: "tone",
        ty: "BadgeTone",
        default: "Neutral",
        description: "Neutral | Primary | Success | Info | Warning | Destructive",
    },
    PropRow {
        name: "variant",
        ty: "BadgeVariant",
        default: "Soft",
        description: "Soft | Solid | Outline surface intensity",
    },
    PropRow {
        name: "size",
        ty: "BadgeSize",
        default: "Md",
        description: "Sm | Md compact metadata badge sizing",
    },
    PropRow {
        name: "dot",
        ty: "bool",
        default: "false",
        description: "Renders a leading status indicator dot",
    },
    PropRow {
        name: "pulse",
        ty: "bool",
        default: "false",
        description: "Pulses the leading dot for live streaming or active states",
    },
];

#[component]
pub(in crate::ui_catalog) fn ButtonStorybookSection() -> Element {
    let mut variant = use_signal(|| "Primary".to_string());
    let mut size = use_signal(|| "Md".to_string());
    let mut disabled = use_signal(|| false);
    let mut loading = use_signal(|| false);
    let mut label = use_signal(|| "Deploy release".to_string());

    let parsed_variant = match variant().as_str() {
        "Secondary" => ButtonVariant::Secondary,
        "Outline" => ButtonVariant::Outline,
        "Ghost" => ButtonVariant::Ghost,
        "Destructive" => ButtonVariant::Destructive,
        _ => ButtonVariant::Primary,
    };
    let parsed_size = match size().as_str() {
        "Xs" => ButtonSize::Xs,
        "Sm" => ButtonSize::Sm,
        "Lg" => ButtonSize::Lg,
        _ => ButtonSize::Md,
    };
    let code = format!(
        "use dioxus::prelude::*;\nuse vmux_ui::components::button::{{Button, ButtonSize, ButtonVariant}};\n\n#[component]\nfn ActionButton() -> Element {{\n    rsx! {{\n        Button {{\n            variant: ButtonVariant::{},\n            size: ButtonSize::{},\n            disabled: {},\n            loading: {},\n            onclick: move |_| {{}},\n            \"{}\"\n        }}\n    }}\n}}",
        variant(),
        size(),
        disabled(),
        loading(),
        label().replace('"', "\\\""),
    );

    rsx! {
        StorybookSection {
            slug: "button",
            category: "Primitives",
            title: "Button",
            description: "Primary, Secondary, Outline, Ghost, and Destructive actions with tactile press scale and keyboard-only focus rings.",
            code,
            props_table: BUTTON_PROPS,
            stage: rsx! {
                Button {
                    variant: parsed_variant,
                    size: parsed_size,
                    disabled: disabled(),
                    loading: loading(),
                    onclick: move |_| {},
                    "{label()}"
                }
            },
            controls: rsx! {
                div { class: "space-y-1.5",
                    span { class: "text-xs font-medium text-foreground", "variant" }
                    div { class: "flex flex-wrap gap-1",
                        for v in ["Primary", "Secondary", "Outline", "Ghost", "Destructive"] {
                            Button {
                                key: "btn-v-{v}",
                                variant: if variant() == v { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                size: ButtonSize::Xs,
                                onclick: move |_| variant.set(v.to_string()),
                                "{v}"
                            }
                        }
                    }
                }
                div { class: "space-y-1.5",
                    span { class: "text-xs font-medium text-foreground", "size" }
                    div { class: "flex flex-wrap gap-1",
                        for sz in ["Xs", "Sm", "Md", "Lg"] {
                            Button {
                                key: "btn-s-{sz}",
                                variant: if size() == sz { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                size: ButtonSize::Xs,
                                onclick: move |_| size.set(sz.to_string()),
                                "{sz}"
                            }
                        }
                    }
                }
                div { class: "flex items-center justify-between text-xs",
                    span { "disabled" }
                    Switch { checked: Some(disabled()), size: SwitchSize::Sm, on_checked_change: move |v| disabled.set(v) }
                }
                div { class: "flex items-center justify-between text-xs",
                    span { "loading" }
                    Switch { checked: Some(loading()), size: SwitchSize::Sm, on_checked_change: move |v| loading.set(v) }
                }
                Input { size: InputSize::Sm, value: label(), oninput: move |e: FormEvent| label.set(e.value()) }
            },
        }
    }
}

#[component]
pub(in crate::ui_catalog) fn BadgeStorybookSection() -> Element {
    let mut tone = use_signal(|| "Success".to_string());
    let mut variant = use_signal(|| "Soft".to_string());
    let mut size = use_signal(|| "Md".to_string());
    let mut dot = use_signal(|| true);
    let mut pulse = use_signal(|| false);
    let mut label = use_signal(|| "CI Green".to_string());

    let parsed_tone = match tone().as_str() {
        "Neutral" => BadgeTone::Neutral,
        "Primary" => BadgeTone::Primary,
        "Info" => BadgeTone::Info,
        "Warning" => BadgeTone::Warning,
        "Destructive" => BadgeTone::Destructive,
        _ => BadgeTone::Success,
    };
    let parsed_variant = match variant().as_str() {
        "Solid" => BadgeVariant::Solid,
        "Outline" => BadgeVariant::Outline,
        _ => BadgeVariant::Soft,
    };
    let parsed_size = if size() == "Sm" {
        BadgeSize::Sm
    } else {
        BadgeSize::Md
    };
    let code = format!(
        "use dioxus::prelude::*;\nuse vmux_ui::components::badge::{{Badge, BadgeSize, BadgeTone, BadgeVariant}};\n\n#[component]\nfn StatusBadge() -> Element {{\n    rsx! {{\n        Badge {{\n            tone: BadgeTone::{},\n            variant: BadgeVariant::{},\n            size: BadgeSize::{},\n            dot: {},\n            pulse: {},\n            \"{}\"\n        }}\n    }}\n}}",
        tone(),
        variant(),
        size(),
        dot(),
        pulse(),
        label().replace('"', "\\\""),
    );

    rsx! {
        StorybookSection {
            slug: "badge",
            category: "Primitives",
            title: "Badge",
            description: "Semantic status pills backed by 3-step tone ramps in Soft, Outline, and Solid variants with optional pulsing dots.",
            code,
            props_table: BADGE_PROPS,
            stage: rsx! {
                Badge {
                    tone: parsed_tone,
                    variant: parsed_variant,
                    size: parsed_size,
                    dot: dot(),
                    pulse: pulse(),
                    "{label()}"
                }
            },
            controls: rsx! {
                div { class: "space-y-1.5",
                    span { class: "text-xs font-medium text-foreground", "tone" }
                    div { class: "flex flex-wrap gap-1",
                        for t_name in ["Neutral", "Primary", "Success", "Info", "Warning", "Destructive"] {
                            Button {
                                key: "bdg-t-{t_name}",
                                variant: if tone() == t_name { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                size: ButtonSize::Xs,
                                onclick: move |_| tone.set(t_name.to_string()),
                                "{t_name}"
                            }
                        }
                    }
                }
                div { class: "space-y-1.5",
                    span { class: "text-xs font-medium text-foreground", "variant" }
                    div { class: "flex flex-wrap gap-1",
                        for v in ["Soft", "Solid", "Outline"] {
                            Button {
                                key: "bdg-v-{v}",
                                variant: if variant() == v { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                size: ButtonSize::Xs,
                                onclick: move |_| variant.set(v.to_string()),
                                "{v}"
                            }
                        }
                    }
                }
                div { class: "space-y-1.5",
                    span { class: "text-xs font-medium text-foreground", "size" }
                    div { class: "flex gap-1",
                        for sz in ["Sm", "Md"] {
                            Button {
                                key: "bdg-s-{sz}",
                                variant: if size() == sz { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                size: ButtonSize::Xs,
                                onclick: move |_| size.set(sz.to_string()),
                                "{sz}"
                            }
                        }
                    }
                }
                div { class: "flex items-center justify-between text-xs",
                    span { "dot" }
                    Switch { checked: Some(dot()), size: SwitchSize::Sm, on_checked_change: move |v| dot.set(v) }
                }
                div { class: "flex items-center justify-between text-xs",
                    span { "pulse" }
                    Switch { checked: Some(pulse()), size: SwitchSize::Sm, on_checked_change: move |v| pulse.set(v) }
                }
                Input { size: InputSize::Sm, value: label(), oninput: move |e: FormEvent| label.set(e.value()) }
            },
        }
    }
}
