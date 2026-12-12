use dioxus::prelude::*;
use vmux_ui::components::avatar::Avatar;
use vmux_ui::components::badge::{Badge, BadgeSize, BadgeTone, BadgeVariant};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant, IconButton, IconButtonSize};
use vmux_ui::components::card::{Card, SectionCard};
use vmux_ui::components::checkbox::{Checkbox, CheckboxTone};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::kbd::{Kbd, KeySequence};
use vmux_ui::components::progress::TaskSteps;
use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::components::switch::{Switch, SwitchSize};
use vmux_ui::components::textarea::{Textarea, TextareaVariant};
use vmux_ui::icon::LineIcon;

use super::ShowcaseSection;

const CODE_BUTTON: &str = r#"use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant, IconButton};
use vmux_ui::icon::LineIcon;

rsx! {
    Button { variant: ButtonVariant::Primary, size: ButtonSize::Md, "Deploy" }
    Button { variant: ButtonVariant::Secondary, "Cancel" }
    Button { variant: ButtonVariant::Destructive, "Delete" }
    IconButton { icon: LineIcon::Plus, label: "Add".into() }
}"#;

const CODE_BADGE: &str = r#"use vmux_ui::components::badge::{Badge, BadgeTone, BadgeVariant};

rsx! {
    Badge { tone: BadgeTone::Success, dot: true, pulse: true, "Online" }
    Badge { tone: BadgeTone::Info, variant: BadgeVariant::Outline, "Synced" }
    Badge { tone: BadgeTone::Destructive, variant: BadgeVariant::Solid, "Failed" }
}"#;

const CODE_AVATAR: &str = r#"use vmux_ui::components::avatar::Avatar;

rsx! {
    Avatar {
        src: None,
        seed: "gregor".into(),
        background: String::new(),
        alt: "Gregor".into(),
        class: "size-9".into(),
    }
}"#;

const CODE_CARD: &str = r#"use vmux_ui::components::card::{Card, SectionCard};

rsx! {
    SectionCard { title: "Workspace".into(), count: Some(2),
        div { class: "px-4 py-3 text-sm", "pulse-api · main" }
    }
}"#;

const CODE_KBD: &str = r#"use vmux_ui::components::kbd::{Kbd, KeySequence};

rsx! {
    Kbd { label: "⌘K".into(), emphasized: true }
    KeySequence { keys: vec!["Ctrl+B".into(), "%".into()] }
}"#;

const CODE_PROGRESS: &str = r#"use vmux_ui::components::progress::TaskSteps;
use vmux_ui::components::skeleton::Skeleton;

rsx! {
    TaskSteps {
        steps: vec!["Choose agent".into(), "Install".into(), "Connect".into()],
        completed_steps: vec![0],
        pending_step: Some(1),
    }
    Skeleton { class: "h-4 w-48" }
}"#;

const CODE_INPUT: &str = r#"use vmux_ui::components::input::{Input, InputSize};

rsx! {
    Input {
        size: InputSize::Md,
        value: query(),
        placeholder: "vmux://ui/",
        oninput: move |e| query.set(e.value()),
    }
}"#;

const CODE_TEXTAREA: &str = r#"use vmux_ui::components::textarea::{Textarea, TextareaVariant};

rsx! {
    Textarea {
        variant: TextareaVariant::Default,
        rows: 3,
        value: notes(),
        oninput: move |e| notes.set(e.value()),
    }
}"#;

const CODE_SWITCH: &str = r#"use vmux_ui::components::switch::{Switch, SwitchSize};

rsx! {
    Switch {
        checked: Some(auto_save()),
        size: SwitchSize::Md,
        on_checked_change: move |v| auto_save.set(v),
    }
}"#;

const CODE_CHECKBOX: &str = r#"use vmux_ui::components::checkbox::{Checkbox, CheckboxTone};

rsx! {
    Checkbox {
        checked: verified(),
        tone: CheckboxTone::Primary,
        on_checked_change: move |v| verified.set(v),
    }
}"#;

const CODE_SEGMENTED: &str = r#"use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};

rsx! {
    SegmentedControl {
        active: target(),
        items: vec![
            SegmentedControlItem::new("desktop", "Desktop"),
            SegmentedControlItem::new("tui", "TUI"),
            SegmentedControlItem::new("web", "Web"),
        ],
        onselect: move |id| target.set(id),
    }
}"#;

#[component]
pub(super) fn PrimitivesFormsSections() -> Element {
    let mut btn_size = use_signal(|| ButtonSize::Md);
    let mut btn_disabled = use_signal(|| false);
    let mut badge_variant = use_signal(|| BadgeVariant::Soft);
    let mut input_size = use_signal(|| InputSize::Md);
    let mut input_disabled = use_signal(|| false);
    let mut query = use_signal(|| "vmux://ui/".to_string());
    let mut invalid_route = use_signal(|| "invalid://route".to_string());
    let mut textarea_variant = use_signal(|| TextareaVariant::Default);
    let mut notes =
        use_signal(|| "Ship pure-data ECS plugins across Desktop, Web, and Mobile.".to_string());
    let mut auto_save = use_signal(|| true);
    let mut verified = use_signal(|| true);
    let mut neutral_check = use_signal(|| false);
    let mut switch_size = use_signal(|| SwitchSize::Md);
    let mut switch_disabled = use_signal(|| false);
    let mut check_disabled = use_signal(|| false);
    let mut segment = use_signal(|| "desktop".to_string());

    rsx! {
        ShowcaseSection {
            slug: "button",
            category: "Primitives",
            title: "Button & IconButton",
            description: "Primary, Secondary, Outline, Ghost, and Destructive actions with consistent focus rings, sizing, and icon-only buttons.",
            code: CODE_BUTTON,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "px-6 py-8",
                        fieldset { disabled: btn_disabled(), class: "flex flex-wrap items-center gap-2.5",
                            Button { variant: ButtonVariant::Primary, size: btn_size(), "Primary" }
                            Button { variant: ButtonVariant::Secondary, size: btn_size(), "Secondary" }
                            Button { variant: ButtonVariant::Outline, size: btn_size(), "Outline" }
                            Button { variant: ButtonVariant::Ghost, size: btn_size(), "Ghost" }
                            Button { variant: ButtonVariant::Destructive, size: btn_size(), "Destructive" }
                            IconButton { icon: LineIcon::Plus, label: "New item".to_string(), variant: ButtonVariant::Secondary, size: IconButtonSize::Md }
                            IconButton { icon: LineIcon::GitBranch, label: "Branch".to_string(), variant: ButtonVariant::Outline, size: IconButtonSize::Md }
                        }
                    }
                    div { class: "flex flex-wrap items-center gap-x-5 gap-y-2 border-t border-border px-5 py-3 text-xs",
                        div { class: "flex items-center gap-1.5",
                            span { class: "font-mono text-[11px] text-text-faint", "size" }
                            for (label, val) in [("xs", ButtonSize::Xs), ("sm", ButtonSize::Sm), ("md", ButtonSize::Md), ("lg", ButtonSize::Lg)] {
                                Button {
                                    key: "{label}",
                                    variant: if btn_size() == val { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                    size: ButtonSize::Xs,
                                    onclick: move |_| btn_size.set(val),
                                    "{label}"
                                }
                            }
                        }
                        div { class: "flex items-center gap-1.5",
                            span { class: "font-mono text-[11px] text-text-faint", "disabled" }
                            Button {
                                variant: if btn_disabled() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                onclick: move |_| btn_disabled.set(!btn_disabled()),
                                if btn_disabled() { "true" } else { "false" }
                            }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "badge",
            category: "Primitives",
            title: "Badge",
            description: "Semantic status pills supporting Soft, Outline, and Solid styles with optional live status dots.",
            code: CODE_BADGE,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "flex flex-wrap items-center gap-2.5 px-6 py-8",
                        Badge { tone: BadgeTone::Primary, variant: badge_variant(), "Primary" }
                        Badge { tone: BadgeTone::Success, variant: badge_variant(), dot: true, pulse: true, "Online" }
                        Badge { tone: BadgeTone::Info, variant: badge_variant(), dot: true, "Synced" }
                        Badge { tone: BadgeTone::Warning, variant: badge_variant(), "Pending" }
                        Badge { tone: BadgeTone::Destructive, variant: badge_variant(), "Error" }
                        Badge { tone: BadgeTone::Neutral, variant: badge_variant(), size: BadgeSize::Md, "v0.0.35" }
                    }
                    div { class: "flex flex-wrap items-center gap-2 border-t border-border px-5 py-3 text-xs",
                        span { class: "font-mono text-[11px] text-text-faint", "variant" }
                        for (label, val) in [("soft", BadgeVariant::Soft), ("outline", BadgeVariant::Outline), ("solid", BadgeVariant::Solid)] {
                            Button {
                                key: "{label}",
                                variant: if badge_variant() == val { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                onclick: move |_| badge_variant.set(val),
                                "{label}"
                            }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "avatar",
            category: "Primitives",
            title: "Avatar",
            description: "Deterministic SVG identicon avatars seeded by profile, Space, or session name—no external image required.",
            code: CODE_AVATAR,
            preview: rsx! {
                div { class: "flex flex-wrap items-center gap-5 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    for (seed, size_cls) in [("gregor", "size-7"), ("product-release", "size-9"), ("research", "size-11"), ("pulse-api", "size-12")] {
                        div { key: "{seed}", class: "flex flex-col items-center gap-2",
                            Avatar {
                                src: None,
                                seed: seed.to_string(),
                                background: String::new(),
                                alt: seed.to_string(),
                                class: size_cls.to_string(),
                            }
                            span { class: "font-mono text-[11px] text-text-faint", "{seed}" }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "card",
            category: "Primitives",
            title: "Card & SectionCard",
            description: "Flat, semantic card containers and titled section cards for grouping settings, lists, and workspace panels.",
            code: CODE_CARD,
            preview: rsx! {
                div { class: "grid gap-4 rounded-2xl border border-border bg-surface/60 p-6 sm:grid-cols-2",
                    Card { class: "gap-2 p-5 py-5",
                        p { class: "text-sm font-semibold text-foreground", "Card Surface" }
                        p { class: "text-xs leading-relaxed text-muted-foreground",
                            crate::ui_catalog::InlineText { text: "Uses semantic `bg-card` and `border-border/70` tokens across every theme preset.".to_string() }
                        }
                    }
                    SectionCard {
                        title: "Connected Services".to_string(),
                        count: Some(2),
                        description: Some("Local daemon and relay endpoints".to_string()),
                        div { class: "flex items-center justify-between px-4 py-2.5 text-xs",
                            span { "Local Service" }
                            Badge { tone: BadgeTone::Success, dot: true, "Ready" }
                        }
                        div { class: "flex items-center justify-between px-4 py-2.5 text-xs",
                            span { "QUIC Relay" }
                            Badge { tone: BadgeTone::Info, "E2EE" }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "kbd",
            category: "Primitives",
            title: "Kbd & KeySequence",
            description: "Consistent keycap badges for single shortcuts and tmux-style chord sequences.",
            code: CODE_KBD,
            preview: rsx! {
                div { class: "flex flex-wrap items-center gap-6 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    div { class: "flex items-center gap-2 text-xs text-text-muted",
                        span { "Command Bar" }
                        Kbd { label: "⌘K".to_string(), emphasized: true }
                    }
                    div { class: "flex items-center gap-2 text-xs text-text-muted",
                        span { "Split Right" }
                        KeySequence { keys: vec!["Ctrl+B".into(), "%".into()], separator: "then".to_string() }
                    }
                    div { class: "flex items-center gap-2 text-xs text-text-muted",
                        span { "New Window" }
                        KeySequence { keys: vec!["⌘".into(), "⇧".into(), "N".into()] }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "progress",
            category: "Primitives",
            title: "TaskSteps & Skeleton",
            description: "Structured step progress indicators and geometry-preserving loading skeletons instead of literal loading text.",
            code: CODE_PROGRESS,
            preview: rsx! {
                div { class: "grid gap-6 rounded-2xl border border-border bg-surface/60 p-6 sm:grid-cols-2",
                    div { class: "rounded-xl border border-border bg-card p-4",
                        TaskSteps {
                            steps: vec![
                                "Choose ACP agent".to_string(),
                                "Verify runtime".to_string(),
                                "Connect workspace".to_string(),
                            ],
                            completed_steps: vec![0],
                            pending_step: Some(1),
                        }
                    }
                    div { class: "space-y-3 rounded-xl border border-border bg-card p-4",
                        Skeleton { class: "h-4 w-36" }
                        Skeleton { class: "h-3 w-full" }
                        Skeleton { class: "h-3 w-4/5" }
                        div { class: "flex gap-2 pt-1",
                            Skeleton { class: "h-7 w-20" }
                            Skeleton { class: "h-7 w-24" }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "input",
            category: "Forms",
            title: "Input",
            description: "Single-line text fields with translucent hairline borders, restrained invalid tint, and crisp keyboard focus.",
            code: CODE_INPUT,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "grid gap-4 px-6 py-8 sm:grid-cols-2",
                        div { class: "space-y-1.5",
                            label { class: "block text-xs font-medium text-text", "Route URL" }
                            Input {
                                size: input_size(),
                                disabled: input_disabled(),
                                value: query(),
                                placeholder: "vmux://ui/",
                                oninput: move |e: FormEvent| query.set(e.value()),
                            }
                        }
                        div { class: "space-y-1.5",
                            label { class: "block text-xs font-medium text-text", "Validated target" }
                            Input {
                                size: input_size(),
                                disabled: input_disabled(),
                                invalid: !invalid_route().starts_with("vmux://"),
                                value: invalid_route(),
                                placeholder: "vmux://...",
                                oninput: move |e: FormEvent| invalid_route.set(e.value()),
                            }
                            if !invalid_route().starts_with("vmux://") {
                                p { class: "text-[11px] text-destructive",
                                    crate::ui_catalog::InlineText { text: "Must start with `vmux://`".to_string() }
                                }
                            }
                        }
                    }
                    div { class: "flex flex-wrap items-center gap-x-5 gap-y-2 border-t border-border px-5 py-3 text-xs",
                        div { class: "flex items-center gap-1.5",
                            span { class: "font-mono text-[11px] text-text-faint", "size" }
                            for (label, val) in [("sm", InputSize::Sm), ("md", InputSize::Md)] {
                                Button {
                                    key: "in-{label}",
                                    variant: if input_size() == val { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                    size: ButtonSize::Xs,
                                    onclick: move |_| input_size.set(val),
                                    "{label}"
                                }
                            }
                        }
                        div { class: "flex items-center gap-1.5",
                            span { class: "font-mono text-[11px] text-text-faint", "disabled" }
                            Button {
                                variant: if input_disabled() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                onclick: move |_| input_disabled.set(!input_disabled()),
                                if input_disabled() { "true" } else { "false" }
                            }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "textarea",
            category: "Forms",
            title: "Textarea",
            description: "Multi-line text surfaces supporting Default, Fade, Outline, and Ghost styles without raw browser resize handles.",
            code: CODE_TEXTAREA,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "space-y-1.5 px-6 py-8",
                        div { class: "flex items-center justify-between text-xs",
                            label { class: "font-medium text-text", "Release notes" }
                            span { class: "font-mono text-[11px] text-text-faint", "{notes().chars().count()} chars" }
                        }
                        Textarea {
                            variant: textarea_variant(),
                            rows: 3,
                            value: notes(),
                            placeholder: "Write a note...",
                            oninput: move |e: FormEvent| notes.set(e.value()),
                        }
                    }
                    div { class: "flex flex-wrap items-center gap-1.5 border-t border-border px-5 py-3 text-xs",
                        span { class: "font-mono text-[11px] text-text-faint", "variant" }
                        for (label, val) in [
                            ("default", TextareaVariant::Default),
                            ("fade", TextareaVariant::Fade),
                            ("outline", TextareaVariant::Outline),
                            ("ghost", TextareaVariant::Ghost),
                        ] {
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
            slug: "switch",
            category: "Forms",
            title: "Switch",
            description: "Accessible toggle switches with spring-eased thumb glide and keyboard focus rings.",
            code: CODE_SWITCH,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "flex flex-wrap items-center gap-8 px-6 py-8",
                        label { class: "inline-flex cursor-pointer select-none items-center gap-2.5 text-sm text-text",
                            Switch {
                                checked: Some(auto_save()),
                                size: switch_size(),
                                disabled: switch_disabled(),
                                on_checked_change: move |v| auto_save.set(v),
                            }
                            span { if auto_save() { "Auto-save enabled" } else { "Auto-save paused" } }
                        }
                    }
                    div { class: "flex flex-wrap items-center gap-x-5 gap-y-2 border-t border-border px-5 py-3 text-xs",
                        div { class: "flex items-center gap-1.5",
                            span { class: "font-mono text-[11px] text-text-faint", "size" }
                            for (label, val) in [("sm", SwitchSize::Sm), ("md", SwitchSize::Md)] {
                                Button {
                                    key: "sw-{label}",
                                    variant: if switch_size() == val { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                    size: ButtonSize::Xs,
                                    onclick: move |_| switch_size.set(val),
                                    "{label}"
                                }
                            }
                        }
                        div { class: "flex items-center gap-1.5",
                            span { class: "font-mono text-[11px] text-text-faint", "disabled" }
                            Button {
                                variant: if switch_disabled() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                onclick: move |_| switch_disabled.set(!switch_disabled()),
                                if switch_disabled() { "true" } else { "false" }
                            }
                        }
                    }
                }
            },
        }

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
                            Checkbox {
                                checked: verified(),
                                disabled: check_disabled(),
                                on_checked_change: move |v| verified.set(v),
                            }
                            span { if verified() { "Require explicit approvals" } else { "Approvals unchecked" } }
                        }
                        label { class: "inline-flex cursor-pointer select-none items-center gap-2.5 text-sm text-text",
                            Checkbox {
                                checked: neutral_check(),
                                tone: CheckboxTone::Neutral,
                                disabled: check_disabled(),
                                on_checked_change: move |v| neutral_check.set(v),
                            }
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
            slug: "segmented-control",
            category: "Forms",
            title: "SegmentedControl",
            description: "Compact single-choice segmented switchers with optional `LineIcon` glyphs.",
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
    }
}
