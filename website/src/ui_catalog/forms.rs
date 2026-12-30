use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::checkbox::{Checkbox, CheckboxTone};
use vmux_ui::components::field::{FieldLayout, FormField};
use vmux_ui::components::inline_edit::EditableText;
use vmux_ui::components::input::Input;
use vmux_ui::components::radio::{RadioGroup, RadioGroupOrientation, RadioOption};
use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};
use vmux_ui::components::select::{SelectField, SelectOptionItem, SelectSize};
use vmux_ui::components::slider::Slider;
use vmux_ui::components::textarea::{Textarea, TextareaVariant};
use vmux_ui::icon::LineIcon;

use super::ShowcaseSection;
use super::storybook::{InputStorybookSection, SwitchStorybookSection};

const CODE_TEXTAREA: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::textarea::{Textarea, TextareaVariant};

#[component]
fn NotesInput() -> Element {
    let mut notes = use_signal(String::new);
    rsx! {
        Textarea {
            variant: TextareaVariant::Default,
            rows: 3,
            value: notes(),
            placeholder: "Write release notes...",
            oninput: move |e: FormEvent| notes.set(e.value()),
        }
    }
}"#;

const CODE_SELECT: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::select::{SelectField, SelectOptionItem};

#[component]
fn ProviderSelect() -> Element {
    let mut provider = use_signal(|| "claude".to_string());
    let items = vec![
        SelectOptionItem::from(("claude", "Claude Code")),
        SelectOptionItem::from(("codex", "Codex")),
        SelectOptionItem::from(("gemini", "Gemini CLI")),
    ];
    rsx! {
        SelectField {
            items,
            value: Some(provider()),
            onselect: move |next| provider.set(next),
        }
    }
}"#;

const CODE_FORM_FIELD: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::field::{FieldLayout, FormField};
use vmux_ui::components::input::Input;

#[component]
fn WorkspaceField() -> Element {
    let mut name = use_signal(|| "pulse-api".to_string());
    rsx! {
        FormField {
            label: "Workspace name".into(),
            html_for: "ws-name".into(),
            description: Some("Visible in the header breadcrumb and relay.".into()),
            layout: FieldLayout::Stacked,
            Input {
                id: "ws-name",
                value: name(),
                oninput: move |e: FormEvent| name.set(e.value()),
            }
        }
    }
}"#;

const CODE_CHECKBOX: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::checkbox::{Checkbox, CheckboxTone};

#[component]
fn VerifiedCheckbox() -> Element {
    let mut verified = use_signal(|| true);
    rsx! {
        Checkbox {
            checked: verified(),
            tone: CheckboxTone::Primary,
            on_checked_change: move |next| verified.set(next),
        }
    }
}"#;

const CODE_RADIO: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::radio::{RadioGroup, RadioOption};

#[component]
fn DensityPicker() -> Element {
    let mut density = use_signal(|| "comfortable".to_string());
    rsx! {
        RadioGroup {
            aria_label: "Density".into(),
            value: density(),
            on_change: move |next| density.set(next),
            options: vec![
                RadioOption {
                    value: "compact".into(),
                    label: "Compact".into(),
                    description: Some("Higher information density".into()),
                    ..RadioOption::default()
                },
                RadioOption {
                    value: "comfortable".into(),
                    label: "Comfortable".into(),
                    description: Some("Balanced breathing room".into()),
                    ..RadioOption::default()
                },
            ],
        }
    }
}"#;

const CODE_SLIDER: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::slider::Slider;

#[component]
fn OpacitySlider() -> Element {
    let mut opacity = use_signal(|| 80.0_f64);
    rsx! {
        Slider {
            aria_label: "Opacity".into(),
            value: opacity(),
            min: 0.0,
            max: 100.0,
            step: 5.0,
            show_value: true,
            unit: "%".into(),
            on_change: move |next| opacity.set(next),
        }
    }
}"#;

const CODE_SEGMENTED: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};

#[component]
fn TargetSwitcher() -> Element {
    let mut target = use_signal(|| "desktop".to_string());
    rsx! {
        SegmentedControl {
            active: target(),
            items: vec![
                SegmentedControlItem {
                    id: "desktop".into(),
                    label: "Desktop".into(),
                    icon: None,
                },
                SegmentedControlItem {
                    id: "tui".into(),
                    label: "TUI".into(),
                    icon: None,
                },
                SegmentedControlItem {
                    id: "web".into(),
                    label: "Web".into(),
                    icon: None,
                },
            ],
            onselect: move |id| target.set(id),
        }
    }
}"#;

const CODE_INLINE_EDIT: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::inline_edit::EditableText;

#[component]
fn WorkspaceTitle() -> Element {
    let mut title = use_signal(|| "PR Review".to_string());
    let editing = use_signal(|| false);
    let draft = use_signal(String::new);
    rsx! {
        EditableText {
            value: title(),
            editing,
            draft,
            display_class: "text-sm font-medium".into(),
            input_class: "rounded border border-control-border px-2 py-0.5 text-sm".into(),
            title: "Rename workspace".into(),
            on_commit: move |next| title.set(next),
        }
    }
}"#;

#[component]
pub(super) fn FormsSections() -> Element {
    let mut textarea_variant = use_signal(|| TextareaVariant::Default);
    let mut notes =
        use_signal(|| "Ship pure-data ECS plugins across Desktop, Web, and Mobile.".to_string());
    let mut provider = use_signal(|| "claude".to_string());
    let mut select_size = use_signal(|| SelectSize::Md);
    let mut field_name = use_signal(|| "pulse-api".to_string());
    let mut verified = use_signal(|| true);
    let mut neutral_check = use_signal(|| false);
    let mut check_disabled = use_signal(|| false);
    let mut density = use_signal(|| "comfortable".to_string());
    let mut radio_orientation = use_signal(|| RadioGroupOrientation::Vertical);
    let mut slider_val = use_signal(|| 72.0_f64);
    let mut slider_disabled = use_signal(|| false);
    let mut segment = use_signal(|| "desktop".to_string());
    let mut editable_title = use_signal(|| "Product Release".to_string());
    let editable_editing = use_signal(|| false);
    let editable_draft = use_signal(|| "Product Release".to_string());

    let select_items = vec![
        SelectOptionItem {
            value: "claude".into(),
            label: "Claude Code".into(),
            secondary: Some("Anthropic ACP".into()),
            disabled: false,
        },
        SelectOptionItem {
            value: "codex".into(),
            label: "Codex".into(),
            secondary: Some("OpenAI ACP".into()),
            disabled: false,
        },
        SelectOptionItem {
            value: "gemini".into(),
            label: "Gemini CLI".into(),
            secondary: Some("Google ACP".into()),
            disabled: false,
        },
        SelectOptionItem {
            value: "vibe".into(),
            label: "Mistral Vibe".into(),
            secondary: Some("Mistral ACP".into()),
            disabled: false,
        },
    ];

    rsx! {
        InputStorybookSection {}

        ShowcaseSection {
            slug: "textarea",
            category: "Forms",
            title: "Textarea",
            description: "Multi-line text surfaces supporting Default, Fade, Outline, and Ghost variants.",
            code: CODE_TEXTAREA,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "space-y-1.5 px-6 py-8",
                        div { class: "flex items-center justify-between text-xs",
                            label { class: "font-medium text-text", "Release notes" }
                            span { class: "font-mono text-[11px] text-text-faint", "{notes().chars().count()} chars" }
                        }
                        Textarea { variant: textarea_variant(), rows: 3, value: notes(), placeholder: "Write a note...", oninput: move |e: FormEvent| notes.set(e.value()) }
                    }
                    div { class: "flex flex-wrap items-center gap-1.5 border-t border-border px-5 py-3 text-xs",
                        span { class: "font-mono text-[11px] text-text-faint", "variant" }
                        for (label, val) in [("default", TextareaVariant::Default), ("fade", TextareaVariant::Fade), ("outline", TextareaVariant::Outline), ("ghost", TextareaVariant::Ghost)] {
                            Button {
                                key: "ta-{label}",
                                variant: if textarea_variant() == val { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                onclick: move |_| textarea_variant.set(val),
                                "{label}"
                            }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "select",
            category: "Forms",
            title: "SelectField",
            description: "Styled option selector with secondary metadata, keyboard dismissal, and invalid ring support.",
            code: CODE_SELECT,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "flex flex-wrap items-center justify-between gap-4 px-6 py-8",
                        div { class: "w-60",
                            SelectField {
                                items: select_items,
                                value: Some(provider()),
                                size: select_size(),
                                onselect: move |v| provider.set(v),
                            }
                        }
                        span { class: "font-mono text-xs text-text-faint", "selected: {provider()}" }
                    }
                    div { class: "flex items-center gap-1.5 border-t border-border px-5 py-3 text-xs",
                        span { class: "font-mono text-[11px] text-text-faint", "size" }
                        for (label, val) in [("sm", SelectSize::Sm), ("md", SelectSize::Md)] {
                            Button {
                                key: "sel-{label}",
                                variant: if select_size() == val { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                onclick: move |_| select_size.set(val),
                                "{label}"
                            }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "form-field",
            category: "Forms",
            title: "FormField",
            description: "Structured field wrapper linking labels, helper descriptions, validation errors, and modified reset actions.",
            code: CODE_FORM_FIELD,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "max-w-lg rounded-xl border border-border bg-card p-4",
                        FormField {
                            label: "Workspace slug".to_string(),
                            html_for: "demo-ws-slug".to_string(),
                            description: Some("Lowercase kebab-case identifier used in URLs and worktrees.".to_string()),
                            error: (field_name().trim().is_empty()).then(|| "Workspace slug is required.".to_string()),
                            layout: FieldLayout::Stacked,
                            dirty: field_name() != "pulse-api",
                            on_reset: move |()| field_name.set("pulse-api".to_string()),
                            Input {
                                id: "demo-ws-slug",
                                invalid: field_name().trim().is_empty(),
                                value: field_name(),
                                oninput: move |e: FormEvent| field_name.set(e.value()),
                            }
                        }
                    }
                }
            },
        }

        SwitchStorybookSection {}

        ShowcaseSection {
            slug: "checkbox",
            category: "Forms",
            title: "Checkbox",
            description: "Tactile checkboxes in Primary and Neutral tones with animated checkmark reveal.",
            code: CODE_CHECKBOX,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "flex flex-wrap items-center gap-8 px-6 py-8",
                        label { class: "inline-flex cursor-pointer select-none items-center gap-2.5 text-sm text-text",
                            Checkbox { checked: verified(), disabled: check_disabled(), on_checked_change: move |v| verified.set(v) }
                            span { if verified() { "Require explicit approvals" } else { "Approvals unchecked" } }
                        }
                        label { class: "inline-flex cursor-pointer select-none items-center gap-2.5 text-sm text-text",
                            Checkbox { checked: neutral_check(), tone: CheckboxTone::Neutral, disabled: check_disabled(), on_checked_change: move |v| neutral_check.set(v) }
                            span { if neutral_check() { "Notify on completion" } else { "Silent background run" } }
                        }
                    }
                    div { class: "flex flex-wrap items-center gap-2 border-t border-border px-5 py-3 text-xs",
                        span { class: "font-mono text-[11px] text-text-faint", "disabled" }
                        Button {
                            variant: if check_disabled() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| check_disabled.set(!check_disabled()),
                            if check_disabled() { "true" } else { "false" }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "radio-group",
            category: "Forms",
            title: "RadioGroup",
            description: "Single-choice radio groups with Arrow/Home/End keyboard stepping, roving tabindex, and disabled option skipping.",
            code: CODE_RADIO,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "px-6 py-8",
                        RadioGroup {
                            aria_label: "Interface density".to_string(),
                            orientation: radio_orientation(),
                            value: density(),
                            on_change: move |next| density.set(next),
                            options: vec![
                                RadioOption {
                                    value: "compact".into(),
                                    label: "Compact".into(),
                                    description: Some("Tighter spacing for dense dashboards".into()),
                                    ..RadioOption::default()
                                },
                                RadioOption {
                                    value: "comfortable".into(),
                                    label: "Comfortable".into(),
                                    description: Some("Default macOS desktop rhythm".into()),
                                    ..RadioOption::default()
                                },
                                RadioOption {
                                    value: "spacious".into(),
                                    label: "Spacious".into(),
                                    description: Some("Touch-friendly spacing".into()),
                                    disabled: true,
                                },
                            ],
                        }
                    }
                    div { class: "flex flex-wrap items-center justify-between gap-2 border-t border-border px-5 py-3 text-xs",
                        div { class: "flex items-center gap-1.5",
                            span { class: "font-mono text-[11px] text-text-faint", "orientation" }
                            for (label, val) in [("vertical", RadioGroupOrientation::Vertical), ("horizontal", RadioGroupOrientation::Horizontal)] {
                                Button {
                                    key: "rad-{label}",
                                    variant: if radio_orientation() == val { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                    size: ButtonSize::Xs,
                                    onclick: move |_| radio_orientation.set(val),
                                    "{label}"
                                }
                            }
                        }
                        span { class: "font-mono text-[11px] text-text-faint", "value: {density()}" }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "slider",
            category: "Forms",
            title: "Slider",
            description: "Bounded numeric slider supporting pointer drag, Arrow/PageUp/PageDown/Home/End stepping, and live tabular readout.",
            code: CODE_SLIDER,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "max-w-md px-6 py-8",
                        Slider {
                            aria_label: "Backdrop translucency".to_string(),
                            value: slider_val(),
                            min: 0.0,
                            max: 100.0,
                            step: 2.0,
                            disabled: slider_disabled(),
                            show_value: true,
                            unit: "%".to_string(),
                            on_change: move |next| slider_val.set(next),
                        }
                    }
                    div { class: "flex items-center gap-2 border-t border-border px-5 py-3 text-xs",
                        span { class: "font-mono text-[11px] text-text-faint", "disabled" }
                        Button {
                            variant: if slider_disabled() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| slider_disabled.set(!slider_disabled()),
                            if slider_disabled() { "true" } else { "false" }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "segmented-control",
            category: "Forms",
            title: "SegmentedControl",
            description: "Compact single-choice segmented switchers with smooth sliding thumb and Arrow/Home/End keyboard navigation.",
            code: CODE_SEGMENTED,
            preview: rsx! {
                div { class: "flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    SegmentedControl {
                        active: segment(),
                        items: vec![
                            SegmentedControlItem { id: "desktop".into(), label: "Desktop".into(), icon: Some(LineIcon::Layout) },
                            SegmentedControlItem { id: "tui".into(), label: "TUI".into(), icon: Some(LineIcon::Terminal) },
                            SegmentedControlItem { id: "web".into(), label: "Web".into(), icon: Some(LineIcon::Globe) },
                        ],
                        onselect: move |id| segment.set(id),
                    }
                    span { class: "font-mono text-xs text-text-faint", "active: {segment()}" }
                }
            },
        }

        ShowcaseSection {
            slug: "inline-edit",
            category: "Forms",
            title: "InlineEdit",
            description: "Click-to-rename inline text editor with optimistic commit, Escape cancellation, and IME composition guard.",
            code: CODE_INLINE_EDIT,
            preview: rsx! {
                div { class: "flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    div { class: "flex items-center gap-2",
                        span { class: "text-xs text-muted-foreground", "Click title to edit:" }
                        EditableText {
                            value: editable_title(),
                            editing: editable_editing,
                            draft: editable_draft,
                            display_class: "rounded-md px-2 py-1 text-sm font-semibold text-foreground hover:bg-surface-hover".to_string(),
                            input_class: "rounded-md border border-control-border bg-control-bg px-2 py-1 text-sm font-semibold text-foreground outline-none focus:border-control-border-focus".to_string(),
                            title: "Rename Space".to_string(),
                            on_commit: move |next| editable_title.set(next),
                        }
                    }
                    span { class: "font-mono text-xs text-text-faint", "value: {editable_title()}" }
                }
            },
        }
    }
}
