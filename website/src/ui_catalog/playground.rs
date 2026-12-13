use dioxus::prelude::*;
use vmux_ui::components::badge::{Badge, BadgeSize, BadgeTone, BadgeVariant};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::notice::{Notice, NoticeKind};
use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};
use vmux_ui::components::switch::{Switch, SwitchSize};

use crate::framework::CodeBlock;
use crate::i18n::t;
use crate::mdx::render::InlineText;
use crate::site::SectionAnchorButton;

struct PropRow {
    name: &'static str,
    ty: &'static str,
    default: &'static str,
    description: &'static str,
}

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

const INPUT_PROPS: &[PropRow] = &[
    PropRow {
        name: "size",
        ty: "InputSize",
        default: "Md",
        description: "Sm | Md | Lg height matching adjacent buttons",
    },
    PropRow {
        name: "value",
        ty: "String",
        default: "\"\"",
        description: "Controlled text value projected from state",
    },
    PropRow {
        name: "placeholder",
        ty: "String",
        default: "\"\"",
        description: "Hint displayed when value is empty",
    },
    PropRow {
        name: "invalid",
        ty: "bool",
        default: "false",
        description: "Applies destructive border and aria-invalid=true",
    },
    PropRow {
        name: "disabled",
        ty: "bool",
        default: "false",
        description: "Prevents editing and dims control surface",
    },
];

const SWITCH_PROPS: &[PropRow] = &[
    PropRow {
        name: "checked",
        ty: "Option<bool>",
        default: "None",
        description: "Controlled checked state",
    },
    PropRow {
        name: "size",
        ty: "SwitchSize",
        default: "Md",
        description: "Sm | Md track and thumb geometry",
    },
    PropRow {
        name: "disabled",
        ty: "bool",
        default: "false",
        description: "Locks toggle state",
    },
    PropRow {
        name: "on_checked_change",
        ty: "EventHandler<bool>",
        default: "noop",
        description: "Called with next boolean value on click or Space/Enter",
    },
];

const NOTICE_PROPS: &[PropRow] = &[
    PropRow {
        name: "kind",
        ty: "NoticeKind",
        default: "Info",
        description: "Info | Warning | Error semantic ramp",
    },
    PropRow {
        name: "message",
        ty: "String",
        default: "required",
        description: "Concise status message rendered with matching icon and tone",
    },
];

#[component]
pub(super) fn InteractivePlaygroundSection() -> Element {
    let mut active_comp = use_signal(|| "button".to_string());
    let mut btn_variant = use_signal(|| "Primary".to_string());
    let mut btn_size = use_signal(|| "Md".to_string());
    let mut btn_disabled = use_signal(|| false);
    let mut btn_loading = use_signal(|| false);
    let mut btn_label = use_signal(|| "Deploy release".to_string());

    let mut badge_tone = use_signal(|| "Success".to_string());
    let mut badge_variant = use_signal(|| "Soft".to_string());
    let mut badge_dot = use_signal(|| true);
    let mut badge_pulse = use_signal(|| false);
    let mut badge_label = use_signal(|| "CI Green".to_string());

    let mut input_size = use_signal(|| "Md".to_string());
    let mut input_invalid = use_signal(|| false);
    let mut input_disabled = use_signal(|| false);
    let mut input_val = use_signal(|| "vmux://git/".to_string());

    let mut switch_checked = use_signal(|| true);
    let mut switch_size = use_signal(|| "Md".to_string());
    let mut switch_disabled = use_signal(|| false);

    let mut notice_kind = use_signal(|| "Info".to_string());
    let mut notice_msg = use_signal(|| "Synced 4 GitHub PR review comments.".to_string());

    let generated_code = match active_comp().as_str() {
        "badge" => format!(
            "use dioxus::prelude::*;\nuse vmux_ui::components::badge::{{Badge, BadgeSize, BadgeTone, BadgeVariant}};\n\n#[component]\nfn StatusBadge() -> Element {{\n    rsx! {{\n        Badge {{\n            tone: BadgeTone::{},\n            variant: BadgeVariant::{},\n            size: BadgeSize::Md,\n            dot: {},\n            pulse: {},\n            \"{}\"\n        }}\n    }}\n}}",
            badge_tone(),
            badge_variant(),
            badge_dot(),
            badge_pulse(),
            badge_label().replace('"', "\\\""),
        ),
        "input" => format!(
            "use dioxus::prelude::*;\nuse vmux_ui::components::input::{{Input, InputSize}};\n\n#[component]\nfn RouteInput() -> Element {{\n    let mut value = use_signal(|| \"{}\".to_string());\n    rsx! {{\n        Input {{\n            size: InputSize::{},\n            value: value(),\n            invalid: {},\n            disabled: {},\n            placeholder: \"vmux://git/\",\n            oninput: move |e: FormEvent| value.set(e.value()),\n        }}\n    }}\n}}",
            input_val().replace('"', "\\\""),
            input_size(),
            input_invalid(),
            input_disabled(),
        ),
        "switch" => format!(
            "use dioxus::prelude::*;\nuse vmux_ui::components::switch::{{Switch, SwitchSize}};\n\n#[component]\nfn SyncSwitch() -> Element {{\n    let mut enabled = use_signal(|| {});\n    rsx! {{\n        Switch {{\n            checked: Some(enabled()),\n            size: SwitchSize::{},\n            disabled: {},\n            on_checked_change: move |next| enabled.set(next),\n        }}\n    }}\n}}",
            switch_checked(),
            switch_size(),
            switch_disabled(),
        ),
        "notice" => format!(
            "use dioxus::prelude::*;\nuse vmux_ui::components::notice::{{Notice, NoticeKind}};\n\n#[component]\nfn SyncNotice() -> Element {{\n    rsx! {{\n        Notice {{\n            kind: NoticeKind::{},\n            message: \"{}\".into(),\n        }}\n    }}\n}}",
            notice_kind(),
            notice_msg().replace('"', "\\\""),
        ),
        _ => format!(
            "use dioxus::prelude::*;\nuse vmux_ui::components::button::{{Button, ButtonSize, ButtonVariant}};\n\n#[component]\nfn ActionButton() -> Element {{\n    rsx! {{\n        Button {{\n            variant: ButtonVariant::{},\n            size: ButtonSize::{},\n            disabled: {},\n            loading: {},\n            onclick: move |_| {{}},\n            \"{}\"\n        }}\n    }}\n}}",
            btn_variant(),
            btn_size(),
            btn_disabled(),
            btn_loading(),
            btn_label().replace('"', "\\\""),
        ),
    };

    let props_table = match active_comp().as_str() {
        "badge" => BADGE_PROPS,
        "input" => INPUT_PROPS,
        "switch" => SWITCH_PROPS,
        "notice" => NOTICE_PROPS,
        _ => BUTTON_PROPS,
    };

    let parsed_btn_variant = match btn_variant().as_str() {
        "Secondary" => ButtonVariant::Secondary,
        "Outline" => ButtonVariant::Outline,
        "Ghost" => ButtonVariant::Ghost,
        "Destructive" => ButtonVariant::Destructive,
        _ => ButtonVariant::Primary,
    };
    let parsed_btn_size = match btn_size().as_str() {
        "Xs" => ButtonSize::Xs,
        "Sm" => ButtonSize::Sm,
        "Lg" => ButtonSize::Lg,
        _ => ButtonSize::Md,
    };
    let parsed_badge_tone = match badge_tone().as_str() {
        "Neutral" => BadgeTone::Neutral,
        "Primary" => BadgeTone::Primary,
        "Info" => BadgeTone::Info,
        "Warning" => BadgeTone::Warning,
        "Destructive" => BadgeTone::Destructive,
        _ => BadgeTone::Success,
    };
    let parsed_badge_variant = match badge_variant().as_str() {
        "Solid" => BadgeVariant::Solid,
        "Outline" => BadgeVariant::Outline,
        _ => BadgeVariant::Soft,
    };
    let parsed_input_size = match input_size().as_str() {
        "Sm" => InputSize::Sm,
        "Lg" => InputSize::Lg,
        _ => InputSize::Md,
    };
    let parsed_switch_size = match switch_size().as_str() {
        "Sm" => SwitchSize::Sm,
        _ => SwitchSize::Md,
    };
    let parsed_notice_kind = match notice_kind().as_str() {
        "Warning" => NoticeKind::Warning,
        "Error" => NoticeKind::Error,
        _ => NoticeKind::Info,
    };

    rsx! {
        section { id: "playground", "data-ui-section": "playground", class: "scroll-mt-24 py-12",
            div { class: "flex flex-wrap items-end justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Interactive Playground" }
                    h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                        span { "Props Playground & Live Code" }
                        SectionAnchorButton { id: "playground".to_string() }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                        InlineText { text: "Configure props live, inspect the complete typed Rust API, and copy self-contained `rsx!` code ready to compile.".to_string() }
                    }
                }
                SegmentedControl {
                    active: active_comp(),
                    items: vec![
                        SegmentedControlItem::new("button", "Button"),
                        SegmentedControlItem::new("badge", "Badge"),
                        SegmentedControlItem::new("input", "Input"),
                        SegmentedControlItem::new("switch", "Switch"),
                        SegmentedControlItem::new("notice", "Notice"),
                    ],
                    onselect: move |next| active_comp.set(next),
                }
            }

            div { class: "mt-5 grid gap-4 lg:grid-cols-[minmax(0,1fr)_18rem]",
                div { class: "flex min-h-48 items-center justify-center rounded-2xl border border-border bg-background p-8",
                    if active_comp() == "badge" {
                        Badge {
                            tone: parsed_badge_tone,
                            variant: parsed_badge_variant,
                            size: BadgeSize::Md,
                            dot: badge_dot(),
                            pulse: badge_pulse(),
                            "{badge_label()}"
                        }
                    } else if active_comp() == "input" {
                        div { class: "w-full max-w-xs",
                            Input {
                                size: parsed_input_size,
                                value: input_val(),
                                invalid: input_invalid(),
                                disabled: input_disabled(),
                                placeholder: "vmux://git/",
                                oninput: move |e: FormEvent| input_val.set(e.value()),
                            }
                        }
                    } else if active_comp() == "switch" {
                        div { class: "flex items-center gap-3",
                            Switch {
                                checked: Some(switch_checked()),
                                size: parsed_switch_size,
                                disabled: switch_disabled(),
                                on_checked_change: move |v| switch_checked.set(v),
                            }
                            span { class: "text-sm text-foreground",
                                if switch_checked() { "Auto-sync enabled" } else { "Auto-sync paused" }
                            }
                        }
                    } else if active_comp() == "notice" {
                        div { class: "w-full max-w-md",
                            Notice { kind: parsed_notice_kind, message: notice_msg() }
                        }
                    } else {
                        Button {
                            variant: parsed_btn_variant,
                            size: parsed_btn_size,
                            disabled: btn_disabled(),
                            loading: btn_loading(),
                            onclick: move |_| {},
                            "{btn_label()}"
                        }
                    }
                }

                div { class: "flex flex-col gap-3 rounded-2xl border border-border bg-card p-4",
                    p { class: "font-mono text-[10px] uppercase tracking-wider text-muted-foreground", "Controls" }
                    if active_comp() == "badge" {
                        div { class: "space-y-1.5",
                            span { class: "text-xs font-medium text-foreground", "tone" }
                            div { class: "flex flex-wrap gap-1",
                                for tone in ["Neutral", "Primary", "Success", "Info", "Warning", "Destructive"] {
                                    Button {
                                        key: "{tone}",
                                        variant: if badge_tone() == tone { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                        size: ButtonSize::Xs,
                                        onclick: move |_| badge_tone.set(tone.to_string()),
                                        "{tone}"
                                    }
                                }
                            }
                        }
                        div { class: "space-y-1.5",
                            span { class: "text-xs font-medium text-foreground", "variant" }
                            div { class: "flex flex-wrap gap-1",
                                for v in ["Soft", "Solid", "Outline"] {
                                    Button {
                                        key: "{v}",
                                        variant: if badge_variant() == v { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                        size: ButtonSize::Xs,
                                        onclick: move |_| badge_variant.set(v.to_string()),
                                        "{v}"
                                    }
                                }
                            }
                        }
                        div { class: "flex items-center justify-between text-xs",
                            span { "dot" }
                            Switch { checked: Some(badge_dot()), size: SwitchSize::Sm, on_checked_change: move |v| badge_dot.set(v) }
                        }
                        div { class: "flex items-center justify-between text-xs",
                            span { "pulse" }
                            Switch { checked: Some(badge_pulse()), size: SwitchSize::Sm, on_checked_change: move |v| badge_pulse.set(v) }
                        }
                        Input { size: InputSize::Sm, value: badge_label(), oninput: move |e: FormEvent| badge_label.set(e.value()) }
                    } else if active_comp() == "input" {
                        div { class: "space-y-1.5",
                            span { class: "text-xs font-medium text-foreground", "size" }
                            div { class: "flex gap-1",
                                for sz in ["Sm", "Md", "Lg"] {
                                    Button {
                                        key: "{sz}",
                                        variant: if input_size() == sz { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                        size: ButtonSize::Xs,
                                        onclick: move |_| input_size.set(sz.to_string()),
                                        "{sz}"
                                    }
                                }
                            }
                        }
                        div { class: "flex items-center justify-between text-xs",
                            span { "invalid" }
                            Switch { checked: Some(input_invalid()), size: SwitchSize::Sm, on_checked_change: move |v| input_invalid.set(v) }
                        }
                        div { class: "flex items-center justify-between text-xs",
                            span { "disabled" }
                            Switch { checked: Some(input_disabled()), size: SwitchSize::Sm, on_checked_change: move |v| input_disabled.set(v) }
                        }
                    } else if active_comp() == "switch" {
                        div { class: "space-y-1.5",
                            span { class: "text-xs font-medium text-foreground", "size" }
                            div { class: "flex gap-1",
                                for sz in ["Sm", "Md"] {
                                    Button {
                                        key: "{sz}",
                                        variant: if switch_size() == sz { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                        size: ButtonSize::Xs,
                                        onclick: move |_| switch_size.set(sz.to_string()),
                                        "{sz}"
                                    }
                                }
                            }
                        }
                        div { class: "flex items-center justify-between text-xs",
                            span { "checked" }
                            Switch { checked: Some(switch_checked()), size: SwitchSize::Sm, on_checked_change: move |v| switch_checked.set(v) }
                        }
                        div { class: "flex items-center justify-between text-xs",
                            span { "disabled" }
                            Switch { checked: Some(switch_disabled()), size: SwitchSize::Sm, on_checked_change: move |v| switch_disabled.set(v) }
                        }
                    } else if active_comp() == "notice" {
                        div { class: "space-y-1.5",
                            span { class: "text-xs font-medium text-foreground", "kind" }
                            div { class: "flex flex-wrap gap-1",
                                for k in ["Info", "Warning", "Error"] {
                                    Button {
                                        key: "{k}",
                                        variant: if notice_kind() == k { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                        size: ButtonSize::Xs,
                                        onclick: move |_| notice_kind.set(k.to_string()),
                                        "{k}"
                                    }
                                }
                            }
                        }
                        Input { size: InputSize::Sm, value: notice_msg(), oninput: move |e: FormEvent| notice_msg.set(e.value()) }
                    } else {
                        div { class: "space-y-1.5",
                            span { class: "text-xs font-medium text-foreground", "variant" }
                            div { class: "flex flex-wrap gap-1",
                                for v in ["Primary", "Secondary", "Outline", "Ghost", "Destructive"] {
                                    Button {
                                        key: "{v}",
                                        variant: if btn_variant() == v { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                        size: ButtonSize::Xs,
                                        onclick: move |_| btn_variant.set(v.to_string()),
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
                                        key: "{sz}",
                                        variant: if btn_size() == sz { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                        size: ButtonSize::Xs,
                                        onclick: move |_| btn_size.set(sz.to_string()),
                                        "{sz}"
                                    }
                                }
                            }
                        }
                        div { class: "flex items-center justify-between text-xs",
                            span { "disabled" }
                            Switch { checked: Some(btn_disabled()), size: SwitchSize::Sm, on_checked_change: move |v| btn_disabled.set(v) }
                        }
                        div { class: "flex items-center justify-between text-xs",
                            span { "loading" }
                            Switch { checked: Some(btn_loading()), size: SwitchSize::Sm, on_checked_change: move |v| btn_loading.set(v) }
                        }
                        Input { size: InputSize::Sm, value: btn_label(), oninput: move |e: FormEvent| btn_label.set(e.value()) }
                    }
                }
            }

            div { class: "mt-4", "data-playground-code": "true",
                CodeBlock {
                    lang: "rust".to_string(),
                    label: format!("Generated RSX · {}", active_comp()),
                    code: generated_code,
                    toast: t("toast-code-copied").to_string(),
                }
            }

            div { class: "mt-4 overflow-x-auto rounded-xl border border-border bg-card",
                table { class: "w-full border-collapse text-left text-xs",
                    thead { class: "border-b border-border bg-background/60 font-mono text-[10px] uppercase tracking-wider text-muted-foreground",
                        tr {
                            th { class: "px-4 py-2.5", "Prop" }
                            th { class: "px-4 py-2.5", "Type" }
                            th { class: "px-4 py-2.5", "Default" }
                            th { class: "px-4 py-2.5", "Description" }
                        }
                    }
                    tbody { class: "divide-y divide-border-subtle",
                        for row in props_table {
                            tr { key: "{row.name}",
                                td { class: "px-4 py-2 font-mono font-medium text-foreground", "{row.name}" }
                                td { class: "px-4 py-2 font-mono text-info", "{row.ty}" }
                                td { class: "px-4 py-2 font-mono text-muted-foreground", "{row.default}" }
                                td { class: "px-4 py-2 text-muted-foreground", "{row.description}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
