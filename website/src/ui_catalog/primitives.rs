use dioxus::prelude::*;
use vmux_ui::components::avatar::{Avatar, Identicon, IdentityOrb, ProviderThumbnail};
use vmux_ui::components::badge::{Badge, BadgeTone};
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
use super::storybook::{BadgeStorybookSection, ButtonStorybookSection};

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

const CODE_AVATAR: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::avatar::{Avatar, Identicon, IdentityOrb, ProviderThumbnail};

#[component]
fn IdentityAvatars() -> Element {
    rsx! {
        Avatar { src: None, seed: "gregor".into(), background: String::new(), alt: "Gregor".into(), class: "size-9".into() }
        ProviderThumbnail { src: None, seed: "mistral-vibe".into(), background: String::new(), alt: "Mistral Vibe".into(), class: "size-9".into() }
        Identicon { seed: "vmux-core".into(), alt: "vmux-core".into(), class: "size-9".into() }
        IdentityOrb { seed: "personal".into(), alt: "personal".into(), class: "size-9".into() }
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
    let mut icon_active = use_signal(|| true);
    let mut progress_value = use_signal(|| 68.0_f64);
    let mut indeterminate = use_signal(|| false);
    let mut copy_count = use_signal(|| 0usize);

    rsx! {
        ButtonStorybookSection {}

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

        BadgeStorybookSection {}

        ShowcaseSection {
            slug: "avatar",
            category: "Primitives",
            title: "Avatar",
            description: "Deterministic SVG profile `Avatar`, ACP `ProviderThumbnail`, project `Identicon`, and circular `IdentityOrb` components—all seeded locally with zero external image requests.",
            code: CODE_AVATAR,
            preview: rsx! {
                div { class: "divide-y divide-border rounded-2xl border border-border bg-surface/60",
                    div { class: "flex flex-col gap-3 px-6 py-5 sm:flex-row sm:items-center sm:gap-6",
                        span { class: "w-32 shrink-0 font-mono text-[11px] font-medium text-text-muted", "Avatar" }
                        div { class: "flex flex-wrap items-end gap-5",
                            for (seed, size_cls) in [
                                ("gregor", "size-7"),
                                ("lumen", "size-8"),
                                ("jade", "size-9"),
                                ("nova", "size-11"),
                                ("orion", "size-12"),
                            ] {
                                div { key: "avatar-{seed}", class: "flex flex-col items-center gap-2",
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
                    }
                    div { class: "flex flex-col gap-3 px-6 py-5 sm:flex-row sm:items-center sm:gap-6",
                        span { class: "w-32 shrink-0 font-mono text-[11px] font-medium text-text-muted", "ProviderThumbnail" }
                        div { class: "flex flex-wrap items-center gap-6",
                            for (seed, label) in [
                                ("mistral-vibe", "Mistral Vibe"),
                                ("claude-acp", "Claude"),
                                ("codex-acp", "Codex"),
                                ("gemini-cli", "Gemini"),
                            ] {
                                div { key: "agent-{seed}", class: "flex flex-col items-center gap-2",
                                    ProviderThumbnail {
                                        src: None,
                                        seed: seed.to_string(),
                                        background: String::new(),
                                        alt: label.to_string(),
                                        class: "size-9 bg-card".to_string(),
                                    }
                                    span { class: "font-mono text-[11px] text-text-faint", "{label}" }
                                }
                            }
                        }
                    }
                    div { class: "flex flex-col gap-3 px-6 py-5 sm:flex-row sm:items-center sm:gap-6",
                        span { class: "w-32 shrink-0 font-mono text-[11px] font-medium text-text-muted", "Identicon" }
                        div { class: "flex flex-wrap items-center gap-6",
                            for seed in ["vmux-core", "edge-relay", "pulse-api", "build-farm"] {
                                div { key: "identicon-{seed}", class: "flex flex-col items-center gap-2",
                                    Identicon {
                                        seed: seed.to_string(),
                                        alt: seed.to_string(),
                                        class: "size-9".to_string(),
                                    }
                                    span { class: "font-mono text-[11px] text-text-faint", "{seed}" }
                                }
                            }
                        }
                    }
                    div { class: "flex flex-col gap-3 px-6 py-5 sm:flex-row sm:items-center sm:gap-6",
                        span { class: "w-32 shrink-0 font-mono text-[11px] font-medium text-text-muted", "IdentityOrb" }
                        div { class: "flex flex-wrap items-center gap-6",
                            for seed in ["personal", "ops-prod", "sandbox", "staging"] {
                                div { key: "orb-{seed}", class: "flex flex-col items-center gap-2",
                                    IdentityOrb {
                                        seed: seed.to_string(),
                                        alt: seed.to_string(),
                                        class: "size-9".to_string(),
                                    }
                                    span { class: "font-mono text-[11px] text-text-faint", "{seed}" }
                                }
                            }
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
