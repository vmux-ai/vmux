use dioxus::prelude::*;
use vmux_ui::components::badge::{Badge, BadgeTone};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::kbd::Kbd;
use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};

use crate::mdx::render::InlineText;
use crate::site::SectionAnchorButton;

#[component]
pub(super) fn DesignSystemGuidesSections() -> Element {
    let mut polarity_scheme = use_signal(|| "light".to_string());
    let mut matrix_scheme = use_signal(|| "light".to_string());
    let presets = [
        ("default", "Default", "255° · Neutral Obsidian"),
        ("paper", "Paper", "72° · Stone & Terracotta"),
        ("latte", "Latte", "58° · Linen & Copper"),
        ("sakura", "Sakura", "350° · Rose & Plum"),
        ("ocean", "Ocean", "232° · Ice & Cobalt"),
        ("studio-dusk", "Studio Dusk", "274° · Linear Violet"),
    ];

    let type_scale = [
        (
            "Display",
            "text-4xl font-semibold tracking-[-0.03em]",
            "Hero & landing headlines",
        ),
        (
            "Heading",
            "text-2xl font-semibold tracking-[-0.02em]",
            "Section titles",
        ),
        (
            "UI",
            "text-ui font-medium",
            "13px · Buttons, inputs, list items",
        ),
        (
            "UI Small",
            "text-ui-sm text-muted-foreground",
            "12px · Controls, secondary labels",
        ),
        (
            "UI XS",
            "text-ui-xs text-muted-foreground",
            "11px · Badges, tabs, metadata",
        ),
        (
            "Mono",
            "font-mono text-ui-xs tabular-nums",
            "Routes, shortcuts, counters",
        ),
    ];

    let keyboard_map = [
        (
            "Tabs / SegmentedControl",
            "ArrowLeft / ArrowRight / Home / End",
            "Roving tabindex + sliding indicator",
        ),
        (
            "RadioGroup",
            "ArrowUp / ArrowDown / ArrowLeft / ArrowRight",
            "Wraps across enabled options",
        ),
        (
            "Accordion",
            "Enter / Space / ArrowUp / ArrowDown / Home / End",
            "Smooth grid-rows height collapse",
        ),
        (
            "Slider",
            "Arrow keys / PageUp / PageDown / Home / End",
            "Clamps and snaps to step",
        ),
        (
            "Dialog / AlertDialog / Popover",
            "Escape / Click outside",
            "Focus return to trigger element",
        ),
        (
            "SplitPane",
            "Arrow keys / Double-click handle",
            "Adjusts ratio or resets default",
        ),
    ];

    let elevation_steps = [
        (
            "01",
            "Recessed Shell",
            "--shell-surface",
            "bg-shell-surface",
            "Side Sheet & window frame",
            "L 0.925",
            "L 0.155",
        ),
        (
            "02",
            "Page Canvas",
            "--background",
            "bg-background",
            "Primary workspace surface",
            "L 0.958",
            "L 0.175",
        ),
        (
            "03",
            "Elevated Card",
            "--card",
            "bg-card shadow-xs",
            "Active items, panels & cards",
            "L 0.992",
            "L 0.215",
        ),
        (
            "04",
            "Floating Overlay",
            "--popover",
            "bg-popover shadow-sm",
            "Menus, popovers & dialogs",
            "L 1.000",
            "L 0.245",
        ),
    ];

    rsx! {
        section { id: "design-principles", "data-ui-section": "design-principles", class: "scroll-mt-24 py-12",
            div { class: "flex flex-wrap items-end justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Guides" }
                    h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                        span { "Elevation & Surface Polarity" }
                        SectionAnchorButton { id: "design-principles".to_string() }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                        InlineText { text: "Both Light and Dark share one depth rule: darker tones recede behind content, and lighter surfaces step forward as elevation increases.".to_string() }
                    }
                }
                SegmentedControl {
                    active: polarity_scheme(),
                    items: vec![
                        SegmentedControlItem {
                            id: "light".into(),
                            label: "Light".into(),
                            icon: None,
                        },
                        SegmentedControlItem {
                            id: "dark".into(),
                            label: "Dark".into(),
                            icon: None,
                        },
                    ],
                    onselect: move |next| polarity_scheme.set(next),
                }
            }

            div {
                class: "vmux-theme-scope mt-5 rounded-2xl border border-border bg-shell-surface p-4 text-foreground sm:p-5",
                "data-theme": "{polarity_scheme()}",
                div { class: "grid gap-3 sm:grid-cols-2 lg:grid-cols-4",
                    for (step, title, token, bg_class, usage, light_l, dark_l) in elevation_steps {
                        div {
                            key: "elev-step-{step}",
                            class: "flex flex-col justify-between rounded-xl border border-border p-4 {bg_class}",
                            div { class: "flex items-center justify-between gap-2 font-mono text-[10px] text-muted-foreground",
                                span { "{step}" }
                                span { if polarity_scheme() == "dark" { "{dark_l}" } else { "{light_l}" } }
                            }
                            div { class: "mt-6",
                                div { class: "text-sm font-semibold text-foreground", "{title}" }
                                div { class: "mt-0.5 font-mono text-[11px] text-muted-foreground", "{token}" }
                                p { class: "mt-2 text-xs leading-relaxed text-muted-foreground", "{usage}" }
                            }
                        }
                    }
                }
            }

            div { class: "mt-4 grid gap-3 sm:grid-cols-2",
                div { class: "rounded-xl border border-success-border bg-success-bg/70 p-4",
                    div { class: "flex items-center gap-2 text-xs font-semibold text-success",
                        span { "Do" }
                        span { class: "font-normal text-muted-foreground", "— Lighter = forward" }
                    }
                    div {
                        class: "vmux-theme-scope mt-3 flex items-center gap-2 rounded-lg border border-border bg-shell-surface p-2 text-xs text-foreground",
                        "data-theme": "{polarity_scheme()}",
                        span { class: "rounded-md bg-card px-3 py-1.5 font-medium text-foreground shadow-xs ring-1 ring-inset ring-border-subtle", "Active item" }
                        span { class: "px-3 py-1.5 text-muted-foreground", "Inactive item" }
                    }
                    p { class: "mt-2.5 text-xs leading-relaxed text-muted-foreground",
                        InlineText { text: "Place active tabs, pins, and stack rows on elevated `--card` so selection pops cleanly off recessed `--shell-surface`.".to_string() }
                    }
                }
                div { class: "rounded-xl border border-destructive-border bg-destructive-bg/70 p-4",
                    div { class: "flex items-center gap-2 text-xs font-semibold text-destructive",
                        span { "Don't" }
                        span { class: "font-normal text-muted-foreground", "— Darker = indented" }
                    }
                    div {
                        class: "vmux-theme-scope mt-3 flex items-center gap-2 rounded-lg border border-border bg-card p-2 text-xs text-foreground",
                        "data-theme": "{polarity_scheme()}",
                        span { class: "rounded-md bg-foreground/[0.11] px-3 py-1.5 font-medium text-foreground", "Active item" }
                        span { class: "px-3 py-1.5 text-muted-foreground", "Inactive item" }
                    }
                    p { class: "mt-2.5 text-xs leading-relaxed text-muted-foreground",
                        "Avoid darkening selected rows on light surfaces—darker fills read as recessed wells or pressed/disabled controls."
                    }
                }
            }
        }

        section { id: "preset-matrix", "data-ui-section": "preset-matrix", class: "scroll-mt-24 py-12",
            div { class: "flex flex-wrap items-end justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Guides" }
                    h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                        span { "6-Preset OKLCH Matrix" }
                        SectionAnchorButton { id: "preset-matrix".to_string() }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                        InlineText { text: "Every preset derives its entire 12-step neutral scale from `--surface-hue` and `--surface-chroma` and is verified against WCAG 2.1 AA contrast in both Light and Dark.".to_string() }
                    }
                }
                SegmentedControl {
                    active: matrix_scheme(),
                    items: vec![
                        SegmentedControlItem {
                            id: "light".into(),
                            label: "Light".into(),
                            icon: None,
                        },
                        SegmentedControlItem {
                            id: "dark".into(),
                            label: "Dark".into(),
                            icon: None,
                        },
                    ],
                    onselect: move |next| matrix_scheme.set(next),
                }
            }
            div { class: "mt-5 grid gap-3 sm:grid-cols-2 lg:grid-cols-3",
                for (id, label, spec) in presets {
                    div {
                        key: "preset-{id}",
                        class: "vmux-theme-scope rounded-xl border border-border bg-background p-4 text-foreground shadow-xs",
                        "data-theme": "{matrix_scheme()}",
                        "data-preset": "{id}",
                        div { class: "flex items-center justify-between gap-2",
                            span { class: "text-sm font-semibold text-foreground", "{label}" }
                            span { class: "font-mono text-[10px] text-muted-foreground", "{spec}" }
                        }
                        div { class: "mt-3 rounded-lg border border-border bg-card p-3",
                            div { class: "flex items-center justify-between gap-2",
                                span { class: "text-xs font-medium text-foreground", "Workspace" }
                                Badge { tone: BadgeTone::Success, dot: true, "AA" }
                            }
                            p { class: "mt-1 text-[11px] text-muted-foreground", "Muted secondary copy on card surface." }
                            div { class: "mt-2.5 flex items-center gap-1.5",
                                Button { variant: ButtonVariant::Primary, size: ButtonSize::Xs, "Primary" }
                                Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, "Secondary" }
                            }
                        }
                    }
                }
            }
        }

        section { id: "typography", "data-ui-section": "typography", class: "scroll-mt-24 py-12",
            p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Guides" }
            h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                span { "Typography" }
                SectionAnchorButton { id: "typography".to_string() }
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                InlineText { text: "Compact desktop type scale from `text-4xl` display headings down to `11px` tabular metadata and monospace routes.".to_string() }
            }
            div { class: "mt-5 divide-y divide-border-subtle rounded-2xl border border-border bg-card",
                for (name, sample_class, note) in type_scale {
                    div { key: "type-{name}", class: "flex items-baseline justify-between gap-4 px-4 py-3",
                        span { class: "{sample_class} truncate", "{name}" }
                        span { class: "shrink-0 text-right font-mono text-[10px] text-muted-foreground", "{note}" }
                    }
                }
            }
        }

        section { id: "elevation", "data-ui-section": "elevation", class: "scroll-mt-24 py-12",
            p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Guides" }
            h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                span { "Elevation" }
                SectionAnchorButton { id: "elevation".to_string() }
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                InlineText { text: "Calm flat hierarchy first: reserve `shadow-xs` for controls, `--shadow-popover` for menus, `--shadow-modal` for dialogs, and `cubic-bezier(0.22, 1, 0.36, 1)` for zero-shift transitions.".to_string() }
            }
            div { class: "mt-5 grid grid-cols-2 gap-3 rounded-2xl border border-border bg-surface-subtle p-4 sm:grid-cols-4",
                div { class: "flex flex-col justify-between rounded-xl border border-border bg-background p-3.5 shadow-xs",
                    span { class: "font-mono text-[11px] font-medium text-foreground", "shadow-xs" }
                    span { class: "text-[11px] text-muted-foreground", "Inputs, buttons, active tabs" }
                }
                div { class: "flex flex-col justify-between rounded-xl border border-border bg-card p-3.5 shadow-sm",
                    span { class: "font-mono text-[11px] font-medium text-foreground", "shadow-sm" }
                    span { class: "text-[11px] text-muted-foreground", "Raised cards & slider thumbs" }
                }
                div { class: "flex flex-col justify-between rounded-xl border border-border bg-popover p-3.5 shadow-[var(--shadow-popover)]",
                    span { class: "font-mono text-[11px] font-medium text-foreground", "--shadow-popover" }
                    span { class: "text-[11px] text-muted-foreground", "Popovers, dropdowns, toasts" }
                }
                div { class: "flex flex-col justify-between rounded-xl border border-border bg-popover p-3.5 shadow-[var(--shadow-modal)]",
                    span { class: "font-mono text-[11px] font-medium text-foreground", "--shadow-modal" }
                    span { class: "text-[11px] text-muted-foreground", "Dialogs & alert confirmations" }
                }
            }
        }

        section { id: "accessibility", "data-ui-section": "accessibility", class: "scroll-mt-24 py-12",
            p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Guides" }
            h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                span { "Accessibility" }
                SectionAnchorButton { id: "accessibility".to_string() }
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                InlineText { text: "Canonical state and keyboard stepping live in pure-data Bevy plugins (`vmux_ecs`: `AccordionPlugin`, `RadioGroupPlugin`, `SliderPlugin`, `PopoverPlugin`, `RovingFocusPlugin`, `DialogStackPlugin`, `ComboboxPlugin`, `NumberFieldPlugin`, `ToggleGroupPlugin`, `CheckboxGroupPlugin`, `TablePlugin`, `DatePickerPlugin`, `OtpInputPlugin`, `PaginationPlugin`, `MenuStatePlugin`, `TabsPlugin`, `ToastPlugin`) while `vmux_ui` renders thin ARIA and terminal (`tui`) views.".to_string() }
            }
            div { class: "mt-5 overflow-x-auto rounded-2xl border border-border bg-card",
                table { class: "w-full border-collapse text-left text-xs",
                    thead { class: "border-b border-border bg-surface-subtle font-mono text-[10px] uppercase tracking-[0.08em] text-muted-foreground",
                        tr {
                            th { class: "px-4 py-2.5", "Primitive" }
                            th { class: "px-4 py-2.5", "Keyboard" }
                            th { class: "px-4 py-2.5", "Behavior" }
                        }
                    }
                    tbody { class: "divide-y divide-border-subtle",
                        for (primitive, keys, behavior) in keyboard_map {
                            tr { key: "a11y-{primitive}",
                                td { class: "px-4 py-2.5 font-medium text-foreground", "{primitive}" }
                                td { class: "px-4 py-2.5",
                                    Kbd { label: keys.to_string() }
                                }
                                td { class: "px-4 py-2.5 text-muted-foreground", "{behavior}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
