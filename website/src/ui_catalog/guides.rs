use dioxus::prelude::*;
use vmux_ui::components::badge::{Badge, BadgeTone};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::kbd::Kbd;
use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};

use crate::mdx::render::InlineText;
use crate::site::SectionAnchorButton;

#[component]
pub(super) fn DesignSystemGuidesSections() -> Element {
    let mut matrix_scheme = use_signal(|| "light".to_string());
    let presets = [
        ("default", "Default", "255° · 0.003"),
        ("paper", "Paper", "78° · 0.012"),
        ("latte", "Latte", "62° · 0.018"),
        ("sakura", "Sakura", "12° · 0.014"),
        ("ocean", "Ocean", "235° · 0.015"),
        ("studio-dusk", "Studio Dusk", "280° · 0.015"),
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

    rsx! {
        section { id: "preset-matrix", "data-ui-section": "preset-matrix", class: "scroll-mt-24 py-12",
            div { class: "flex flex-wrap items-end justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Design Guide" }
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
                        SegmentedControlItem::new("light", "Light"),
                        SegmentedControlItem::new("dark", "Dark"),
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

        section { id: "typography-elevation", "data-ui-section": "typography-elevation", class: "scroll-mt-24 py-12",
            p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Design Guide" }
            h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                span { "Typography, Elevation & Motion" }
                SectionAnchorButton { id: "typography-elevation".to_string() }
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                InlineText { text: "Calm flat hierarchy first: reserve `shadow-xs` for controls, `--shadow-popover` for menus, `--shadow-modal` for dialogs, and `cubic-bezier(0.22, 1, 0.36, 1)` for zero-shift transitions.".to_string() }
            }
            div { class: "mt-5 grid gap-4 lg:grid-cols-2",
                div { class: "divide-y divide-border-subtle rounded-2xl border border-border bg-card",
                    for (name, sample_class, note) in type_scale {
                        div { key: "type-{name}", class: "flex items-baseline justify-between gap-4 px-4 py-3",
                            span { class: "{sample_class} truncate", "{name}" }
                            span { class: "shrink-0 text-right font-mono text-[10px] text-muted-foreground", "{note}" }
                        }
                    }
                }
                div { class: "grid grid-cols-2 gap-3 rounded-2xl border border-border bg-surface-subtle p-4",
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
        }

        section { id: "accessibility", "data-ui-section": "accessibility", class: "scroll-mt-24 py-12",
            p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Design Guide" }
            h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                span { "Accessibility & ECS Primitive Contracts" }
                SectionAnchorButton { id: "accessibility".to_string() }
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                InlineText { text: "Canonical state and keyboard stepping live in pure-data Bevy plugins (`vmux_ecs`: `AccordionPlugin`, `RadioGroupPlugin`, `SliderPlugin`, `PopoverPlugin`, `RovingFocusPlugin`, `DialogStackPlugin`, `ComboboxPlugin`, `NumberFieldPlugin`, `ToggleGroupPlugin`, `CheckboxGroupPlugin`, `TablePlugin`, `DatePickerPlugin`, `OtpInputPlugin`, `PaginationPlugin`, `MenuStatePlugin`, `TabsPlugin`, `ToastPlugin`) while `vmux_ui` and `vmux_tui_dom` render thin ARIA/terminal views.".to_string() }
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
