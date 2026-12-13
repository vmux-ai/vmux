use dioxus::prelude::*;
use vmux_ui::components::avatar::Avatar;
use vmux_ui::components::badge::{Badge, BadgeSize, BadgeTone, BadgeVariant};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant, IconButton, IconButtonSize};
use vmux_ui::components::card::{Card, SectionCard};
use vmux_ui::components::copy::CopyButton;
use vmux_ui::components::kbd::{Kbd, KeySequence};
use vmux_ui::components::progress::{Progress, ProgressIndicator, TaskSteps};
use vmux_ui::components::separator::{Separator, SeparatorOrientation};
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::components::slider::Slider;
use vmux_ui::icon::LineIcon;

use super::ShowcaseSection;

const CODE_BUTTON: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};

#[component]
fn ActionButtons() -> Element {
    rsx! {
        Button { variant: ButtonVariant::Primary, size: ButtonSize::Md, "Deploy" }
        Button { variant: ButtonVariant::Secondary, "Cancel" }
        Button { variant: ButtonVariant::Outline, "Preview" }
        Button { variant: ButtonVariant::Ghost, "Dismiss" }
        Button { variant: ButtonVariant::Destructive, "Delete" }
    }
}"#;

const CODE_ICON_BUTTON: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::button::{ButtonVariant, IconButton, IconButtonSize};
use vmux_ui::icon::LineIcon;

#[component]
fn ToolbarIcons() -> Element {
    rsx! {
        IconButton { icon: LineIcon::Plus, label: "New item".into(), variant: ButtonVariant::Secondary, size: IconButtonSize::Md }
        IconButton { icon: LineIcon::Check, label: "Verify".into(), active: true }
        IconButton { icon: LineIcon::Trash, label: "Delete".into(), destructive: true }
    }
}"#;

const CODE_BADGE: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::badge::{Badge, BadgeTone, BadgeVariant};

#[component]
fn StatusBadges() -> Element {
    rsx! {
        Badge { tone: BadgeTone::Success, dot: true, pulse: true, "Online" }
        Badge { tone: BadgeTone::Info, variant: BadgeVariant::Outline, "Synced" }
        Badge { tone: BadgeTone::Destructive, variant: BadgeVariant::Solid, "Failed" }
    }
}"#;

const CODE_AVATAR: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::avatar::Avatar;

#[component]
fn ProfileAvatar() -> Element {
    rsx! {
        Avatar { src: None, seed: "gregor".into(), background: String::new(), alt: "Gregor".into(), class: "size-9".into() }
    }
}"#;

const CODE_CARD: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::card::Card;

#[component]
fn SurfaceCard() -> Element {
    rsx! {
        Card { class: "gap-2 p-5",
            p { class: "text-sm font-semibold", "Card Surface" }
            p { class: "text-xs text-muted-foreground", "Elevated forward container." }
        }
    }
}"#;

const CODE_SECTION_CARD: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::card::SectionCard;

#[component]
fn ServicesSection() -> Element {
    rsx! {
        SectionCard { title: "Connected Services".into(), count: Some(2),
            div { class: "px-4 py-2.5 text-xs", "Local Service" }
        }
    }
}"#;

const CODE_SEPARATOR: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::separator::{Separator, SeparatorOrientation};

#[component]
fn Dividers() -> Element {
    rsx! {
        Separator {}
        Separator { label: Some("or".into()), decorative: false }
        Separator { orientation: SeparatorOrientation::Vertical }
    }
}"#;

const CODE_KBD: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::kbd::{Kbd, KeySequence};

#[component]
fn ShortcutHints() -> Element {
    rsx! {
        Kbd { label: "⌘K".into(), emphasized: true }
        KeySequence { keys: vec!["Ctrl+B".into(), "%".into()], separator: "then".into() }
    }
}"#;

const CODE_PROGRESS: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::progress::{Progress, ProgressIndicator};

#[component]
fn BuildProgress() -> Element {
    rsx! {
        Progress { value: Some(68.0), max: 100.0,
            ProgressIndicator {}
        }
    }
}"#;

const CODE_TASK_STEPS: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::progress::TaskSteps;

#[component]
fn SetupSteps() -> Element {
    rsx! {
        TaskSteps {
            steps: vec!["Choose agent".into(), "Verify runtime".into(), "Connect".into()],
            completed_steps: vec![0],
            pending_step: Some(1),
        }
    }
}"#;

const CODE_SKELETON: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::skeleton::Skeleton;

#[component]
fn LoadingRow() -> Element {
    rsx! {
        Skeleton { class: "h-4 w-36" }
        Skeleton { class: "h-3 w-full" }
    }
}"#;

const CODE_COPY_BUTTON: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::copy::CopyButton;

#[component]
fn InstallCopy() -> Element {
    rsx! {
        CopyButton { text: "brew install vmux-ai/tap/vmux".into() }
    }
}"#;

#[component]
pub(super) fn PrimitivesSections() -> Element {
    let mut btn_size = use_signal(|| ButtonSize::Md);
    let mut btn_disabled = use_signal(|| false);
    let mut icon_active = use_signal(|| true);
    let mut badge_variant = use_signal(|| BadgeVariant::Soft);
    let mut progress_value = use_signal(|| 68.0_f64);
    let mut indeterminate = use_signal(|| false);
    let mut copy_count = use_signal(|| 0usize);

    rsx! {
        ShowcaseSection {
            slug: "button",
            category: "Primitives",
            title: "Button",
            description: "Primary, Secondary, Outline, Ghost, and Destructive actions with tactile press scale and keyboard-only focus rings.",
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
            slug: "icon-button",
            category: "Primitives",
            title: "IconButton",
            description: "Square icon-only actions supporting active pressed toggles, destructive hover tones, and built-in tooltips.",
            code: CODE_ICON_BUTTON,
            preview: rsx! {
                div { class: "flex flex-wrap items-center gap-3 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    IconButton { icon: LineIcon::Plus, label: "New item".to_string(), variant: ButtonVariant::Secondary, size: IconButtonSize::Md, tooltip: Some("New item".to_string()) }
                    IconButton { icon: LineIcon::GitBranch, label: "Branch".to_string(), variant: ButtonVariant::Outline, size: IconButtonSize::Md, tooltip: Some("Switch branch".to_string()) }
                    IconButton { icon: LineIcon::Check, label: "Verify".to_string(), active: icon_active(), size: IconButtonSize::Md, tooltip: Some("Toggle verified".to_string()), onclick: move |_| icon_active.set(!icon_active()) }
                    IconButton { icon: LineIcon::Trash, label: "Delete".to_string(), destructive: true, size: IconButtonSize::Md, tooltip: Some("Delete".to_string()) }
                }
            },
        }

        ShowcaseSection {
            slug: "badge",
            category: "Primitives",
            title: "Badge",
            description: "Semantic status pills backed by 3-step tone ramps in Soft, Outline, and Solid variants with optional pulsing dots.",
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
                            Avatar { src: None, seed: seed.to_string(), background: String::new(), alt: seed.to_string(), class: size_cls.to_string() }
                            span { class: "font-mono text-[11px] text-text-faint", "{seed}" }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "card",
            category: "Primitives",
            title: "Card",
            description: "Flat semantic container cards built on `--card` and alpha `--border` tokens.",
            code: CODE_CARD,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    Card { class: "max-w-md gap-2 p-5 py-5",
                        p { class: "text-sm font-semibold text-foreground", "Workspace Snapshot" }
                        p { class: "text-xs leading-relaxed text-muted-foreground",
                            crate::ui_catalog::InlineText { text: "Uses semantic `bg-card` and `border-border` tokens across all 6 OKLCH presets.".to_string() }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "section-card",
            category: "Primitives",
            title: "SectionCard",
            description: "Titled list card with count badge and divided rows for settings and service inventories.",
            code: CODE_SECTION_CARD,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "max-w-md",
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
                }
            },
        }

        ShowcaseSection {
            slug: "separator",
            category: "Primitives",
            title: "Separator",
            description: "Horizontal, vertical, and inline-labeled hairline dividers with optional semantic ARIA orientation.",
            code: CODE_SEPARATOR,
            preview: rsx! {
                div { class: "space-y-4 rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "flex h-6 items-center gap-3 text-xs text-text-muted",
                        span { "Desktop" }
                        Separator { orientation: SeparatorOrientation::Vertical, decorative: false }
                        span { "TUI" }
                        Separator { orientation: SeparatorOrientation::Vertical, decorative: false }
                        span { "Web" }
                    }
                    Separator {}
                    Separator { label: Some("or continue with".to_string()), decorative: false }
                }
            },
        }

        ShowcaseSection {
            slug: "kbd",
            category: "Primitives",
            title: "Kbd & KeySequence",
            description: "Consistent keycap badges for single shortcuts and multi-key chord sequences.",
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
            title: "Progress",
            description: "Determinate and indeterminate linear progress bar with ARIA value semantics.",
            code: CODE_PROGRESS,
            preview: rsx! {
                div { class: "space-y-4 rounded-2xl border border-border bg-surface/60 p-6",
                    Progress {
                        value: (!indeterminate()).then_some(progress_value()),
                        max: 100.0,
                        ProgressIndicator {}
                    }
                    div { class: "flex flex-wrap items-center gap-4",
                        div { class: "min-w-48 flex-1",
                            Slider {
                                aria_label: "Progress value".to_string(),
                                value: progress_value(),
                                min: 0.0,
                                max: 100.0,
                                step: 1.0,
                                show_value: true,
                                unit: "%".to_string(),
                                disabled: indeterminate(),
                                on_change: move |next| progress_value.set(next),
                            }
                        }
                        Button {
                            variant: if indeterminate() { ButtonVariant::Secondary } else { ButtonVariant::Outline },
                            size: ButtonSize::Xs,
                            onclick: move |_| indeterminate.set(!indeterminate()),
                            if indeterminate() { "Indeterminate: on" } else { "Indeterminate: off" }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "task-steps",
            category: "Primitives",
            title: "TaskSteps",
            description: "Numbered vertical step checklists with completed badges and active pending indicators.",
            code: CODE_TASK_STEPS,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "max-w-sm rounded-xl border border-border bg-card p-4",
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
                }
            },
        }

        ShowcaseSection {
            slug: "skeleton",
            category: "Primitives",
            title: "Skeleton",
            description: "Geometry-preserving shimmer placeholders replacing literal loading copy.",
            code: CODE_SKELETON,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "max-w-sm space-y-3 rounded-xl border border-border bg-card p-4",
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
            slug: "copy-button",
            category: "Primitives",
            title: "CopyButton",
            description: "One-click clipboard trigger with timed checkmark confirmation.",
            code: CODE_COPY_BUTTON,
            preview: rsx! {
                div { class: "flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    div { class: "inline-flex items-center gap-2 rounded-lg border border-border bg-card px-3 py-1.5 font-mono text-xs text-foreground",
                        span { "brew install vmux-ai/tap/vmux" }
                        CopyButton {
                            text: "brew install vmux-ai/tap/vmux".to_string(),
                            on_copied: move |()| copy_count.set(copy_count() + 1),
                        }
                    }
                    span { class: "font-mono text-xs text-text-faint", "copied: {copy_count()}" }
                }
            },
        }
    }
}
