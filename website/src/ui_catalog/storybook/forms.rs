use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::notice::{Notice, NoticeKind};
use vmux_ui::components::switch::{Switch, SwitchSize};

use crate::mdx::render::InlineText;

use super::{PropRow, StorybookSection};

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
pub(in crate::ui_catalog) fn InputStorybookSection() -> Element {
    let mut size = use_signal(|| "Md".to_string());
    let mut invalid = use_signal(|| false);
    let mut disabled = use_signal(|| false);
    let mut value = use_signal(|| "vmux://git/".to_string());

    let parsed_size = match size().as_str() {
        "Sm" => InputSize::Sm,
        "Lg" => InputSize::Lg,
        _ => InputSize::Md,
    };
    let code = format!(
        "use dioxus::prelude::*;\nuse vmux_ui::components::input::{{Input, InputSize}};\n\n#[component]\nfn RouteInput() -> Element {{\n    let mut value = use_signal(|| \"{}\".to_string());\n    rsx! {{\n        Input {{\n            size: InputSize::{},\n            value: value(),\n            invalid: {},\n            disabled: {},\n            placeholder: \"vmux://git/\",\n            oninput: move |e: FormEvent| value.set(e.value()),\n        }}\n    }}\n}}",
        value().replace('"', "\\\""),
        size(),
        invalid(),
        disabled(),
    );

    rsx! {
        StorybookSection {
            slug: "input",
            category: "Forms",
            title: "Input",
            description: "Single-line text fields with translucent hairline borders, restrained invalid tint, and crisp keyboard focus.",
            code,
            props_table: INPUT_PROPS,
            stage: rsx! {
                div { class: "w-full max-w-xs space-y-1.5",
                    label { class: "block text-xs font-medium text-text", "Route URL" }
                    Input {
                        size: parsed_size,
                        value: value(),
                        invalid: invalid(),
                        disabled: disabled(),
                        placeholder: "vmux://git/",
                        oninput: move |e: FormEvent| value.set(e.value()),
                    }
                    if invalid() {
                        p { class: "text-[11px] text-destructive",
                            InlineText { text: "Must start with `vmux://`".to_string() }
                        }
                    }
                }
            },
            controls: rsx! {
                div { class: "space-y-1.5",
                    span { class: "text-xs font-medium text-foreground", "size" }
                    div { class: "flex gap-1",
                        for sz in ["Sm", "Md", "Lg"] {
                            Button {
                                key: "in-s-{sz}",
                                variant: if size() == sz { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                size: ButtonSize::Xs,
                                onclick: move |_| size.set(sz.to_string()),
                                "{sz}"
                            }
                        }
                    }
                }
                div { class: "flex items-center justify-between text-xs",
                    span { "invalid" }
                    Switch { checked: Some(invalid()), size: SwitchSize::Sm, on_checked_change: move |v| invalid.set(v) }
                }
                div { class: "flex items-center justify-between text-xs",
                    span { "disabled" }
                    Switch { checked: Some(disabled()), size: SwitchSize::Sm, on_checked_change: move |v| disabled.set(v) }
                }
            },
        }
    }
}

#[component]
pub(in crate::ui_catalog) fn SwitchStorybookSection() -> Element {
    let mut checked = use_signal(|| true);
    let mut size = use_signal(|| "Md".to_string());
    let mut disabled = use_signal(|| false);

    let parsed_size = if size() == "Sm" {
        SwitchSize::Sm
    } else {
        SwitchSize::Md
    };
    let code = format!(
        "use dioxus::prelude::*;\nuse vmux_ui::components::switch::{{Switch, SwitchSize}};\n\n#[component]\nfn SyncSwitch() -> Element {{\n    let mut enabled = use_signal(|| {});\n    rsx! {{\n        Switch {{\n            checked: Some(enabled()),\n            size: SwitchSize::{},\n            disabled: {},\n            on_checked_change: move |next| enabled.set(next),\n        }}\n    }}\n}}",
        checked(),
        size(),
        disabled(),
    );

    rsx! {
        StorybookSection {
            slug: "switch",
            category: "Forms",
            title: "Switch",
            description: "Accessible toggle switches with spring-eased thumb glide and keyboard focus rings.",
            code,
            props_table: SWITCH_PROPS,
            stage: rsx! {
                label { class: "inline-flex cursor-pointer select-none items-center gap-2.5 text-sm text-text",
                    Switch {
                        checked: Some(checked()),
                        size: parsed_size,
                        disabled: disabled(),
                        on_checked_change: move |v| checked.set(v),
                    }
                    span { if checked() { "Auto-save enabled" } else { "Auto-save paused" } }
                }
            },
            controls: rsx! {
                div { class: "space-y-1.5",
                    span { class: "text-xs font-medium text-foreground", "size" }
                    div { class: "flex gap-1",
                        for sz in ["Sm", "Md"] {
                            Button {
                                key: "sw-s-{sz}",
                                variant: if size() == sz { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                size: ButtonSize::Xs,
                                onclick: move |_| size.set(sz.to_string()),
                                "{sz}"
                            }
                        }
                    }
                }
                div { class: "flex items-center justify-between text-xs",
                    span { "checked" }
                    Switch { checked: Some(checked()), size: SwitchSize::Sm, on_checked_change: move |v| checked.set(v) }
                }
                div { class: "flex items-center justify-between text-xs",
                    span { "disabled" }
                    Switch { checked: Some(disabled()), size: SwitchSize::Sm, on_checked_change: move |v| disabled.set(v) }
                }
            },
        }
    }
}

#[component]
pub(in crate::ui_catalog) fn NoticeStorybookSection() -> Element {
    let mut kind = use_signal(|| "Info".to_string());
    let mut message =
        use_signal(|| "Linux VM running · Docker ready on localhost:8080".to_string());

    let parsed_kind = match kind().as_str() {
        "Warning" => NoticeKind::Warning,
        "Error" => NoticeKind::Error,
        _ => NoticeKind::Info,
    };
    let code = format!(
        "use dioxus::prelude::*;\nuse vmux_ui::components::notice::{{Notice, NoticeKind}};\n\n#[component]\nfn StatusNotice() -> Element {{\n    rsx! {{\n        Notice {{\n            kind: NoticeKind::{},\n            message: \"{}\".into(),\n        }}\n    }}\n}}",
        kind(),
        message().replace('"', "\\\""),
    );

    rsx! {
        StorybookSection {
            slug: "notice",
            category: "Feedback",
            title: "Notice",
            description: "Inline status banners for Info, Warning, and Error messages.",
            code,
            props_table: NOTICE_PROPS,
            stage: rsx! {
                div { class: "w-full max-w-md",
                    Notice { kind: parsed_kind, message: message() }
                }
            },
            controls: rsx! {
                div { class: "space-y-1.5",
                    span { class: "text-xs font-medium text-foreground", "kind" }
                    div { class: "flex flex-wrap gap-1",
                        for k in ["Info", "Warning", "Error"] {
                            Button {
                                key: "ntc-k-{k}",
                                variant: if kind() == k { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                size: ButtonSize::Xs,
                                onclick: move |_| kind.set(k.to_string()),
                                "{k}"
                            }
                        }
                    }
                }
                Input { size: InputSize::Sm, value: message(), oninput: move |e: FormEvent| message.set(e.value()) }
            },
        }
    }
}
