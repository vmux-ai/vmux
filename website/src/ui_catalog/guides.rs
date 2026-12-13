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

    rsx! {
        section { id: "design-principles", "data-ui-section": "design-principles", class: "scroll-mt-24 py-12",
            p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Guides" }
            h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                span { "Design Principles" }
                SectionAnchorButton { id: "design-principles".to_string() }
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                InlineText { text: "Visual rules shared across Desktop, TUI, Mobile, and Web: lighter surfaces sit forward, darker tones indent into recessed wells, and spatial chrome stays subordinate to live work.".to_string() }
            }
            div { class: "mt-6 grid gap-4 lg:grid-cols-2",
                div { class: "rounded-2xl border border-border bg-card p-5",
                    div { class: "flex items-center justify-between gap-2",
                        span { class: "text-sm font-semibold text-foreground", "1. Elevation & Light Polarity" }
                        span { class: "font-mono text-[10px] text-muted-foreground", "Lighter = Forward · Darker = Indented" }
                    }
                    p { class: "mt-1.5 text-xs leading-relaxed text-muted-foreground",
                        InlineText { text: "Both Light and Dark share one depth model: `--shell-surface` recesses chrome, `--muted` indents tracks/wells, `--background` holds the page canvas, `--card` lifts active cards forward, and `--popover` floats above.".to_string() }
                    }
                    div { class: "mt-4 grid gap-2 sm:grid-cols-2",
                        for (scheme, label) in [("light", "Light Polarity"), ("dark", "Dark Polarity")] {
                            div {
                                key: "elev-{scheme}",
                                class: "vmux-theme-scope rounded-xl border border-border bg-shell-surface p-3 text-foreground",
                                "data-theme": "{scheme}",
                                div { class: "font-mono text-[10px] text-muted-foreground", "{label} · Shell" }
                                div { class: "mt-2 rounded-lg border border-border-subtle bg-background p-2.5",
                                    div { class: "font-mono text-[9px] text-muted-foreground", "Canvas (--background)" }
                                    div { class: "mt-1.5 flex items-center gap-1.5",
                                        div { class: "flex-1 rounded-md bg-muted px-2 py-1 font-mono text-[9px] text-muted-foreground", "Indented (--muted)" }
                                        div { class: "flex-1 rounded-md border border-border-subtle bg-card px-2 py-1 font-mono text-[9px] font-medium text-foreground shadow-xs", "Forward (--card)" }
                                    }
                                    div { class: "mt-1.5 rounded-md border border-border bg-popover px-2 py-1 font-mono text-[9px] font-medium text-foreground shadow-sm", "Overlay (--popover)" }
                                }
                            }
                        }
                    }
                    div { class: "mt-3 grid grid-cols-2 gap-2 text-[11px]",
                        div { class: "rounded-lg border border-success-border bg-success-bg p-2.5",
                            div { class: "font-semibold text-success", "Do" }
                            p { class: "mt-0.5 text-muted-foreground",
                                InlineText { text: "Lift active tabs, pins, and cards onto brighter `--card` on recessed chrome.".to_string() }
                            }
                        }
                        div { class: "rounded-lg border border-destructive-border bg-destructive-bg p-2.5",
                            div { class: "font-semibold text-destructive", "Don't" }
                            p { class: "mt-0.5 text-muted-foreground", "Darken active items on Light shells—it reads as sunken or disabled." }
                        }
                    }
                }

                div { class: "rounded-2xl border border-border bg-card p-5",
                    div { class: "flex items-center justify-between gap-2",
                        span { class: "text-sm font-semibold text-foreground", "2. Spatial Workspace Anatomy" }
                        span { class: "font-mono text-[10px] text-muted-foreground", "Window → Side Sheet → Pane → Stack" }
                    }
                    p { class: "mt-1.5 text-xs leading-relaxed text-muted-foreground",
                        InlineText { text: "Default engineering review uses two panes—Session beside `vmux://git/`—with full files opening as Stacks on top of Git only when deeper context is needed.".to_string() }
                    }
                    div { class: "mt-4 rounded-xl border border-border bg-shell-surface p-3",
                        div { class: "mb-2 flex items-center gap-1.5",
                            span { class: "size-2 rounded-full bg-destructive/70" }
                            span { class: "size-2 rounded-full bg-warning/70" }
                            span { class: "size-2 rounded-full bg-success/70" }
                            span { class: "ml-2 rounded bg-card px-2 py-0.5 font-mono text-[9px] font-medium text-foreground shadow-xs", "PR Review" }
                            span { class: "rounded px-2 py-0.5 font-mono text-[9px] text-muted-foreground", "Start" }
                        }
                        div { class: "grid grid-cols-[4.5rem_minmax(0,1fr)_minmax(0,1fr)] gap-2",
                            div { class: "flex flex-col gap-1 rounded-lg bg-background/70 p-1.5",
                                span { class: "font-mono text-[8px] uppercase text-muted-foreground", "Sheet" }
                                div { class: "rounded bg-card px-1.5 py-1 font-mono text-[8px] font-medium text-foreground shadow-xs", "Git" }
                                div { class: "rounded px-1.5 py-1 font-mono text-[8px] text-muted-foreground", "router.rs" }
                            }
                            div { class: "rounded-lg border border-border-subtle bg-background p-2",
                                span { class: "font-mono text-[9px] font-semibold text-foreground", "Pane 1 · Session" }
                                div { class: "mt-1.5 space-y-1",
                                    div { class: "h-2 w-4/5 rounded bg-muted" }
                                    div { class: "rounded bg-card p-1.5 font-mono text-[8px] text-muted-foreground shadow-xs", "Fixed #1 + 14 tests pass" }
                                }
                            }
                            div { class: "rounded-lg border border-border-subtle bg-background p-2",
                                div { class: "flex items-center justify-between",
                                    span { class: "font-mono text-[9px] font-semibold text-foreground", "Pane 2 · Git" }
                                    span { class: "rounded bg-card px-1 font-mono text-[8px] text-muted-foreground shadow-xs", "+Stack" }
                                }
                                div { class: "mt-1.5 space-y-1 font-mono text-[8px]",
                                    div { class: "rounded bg-git-added px-1.5 py-0.5 text-git-added-foreground", "+ delay.min(max)" }
                                    div { class: "rounded bg-primary-bg px-1.5 py-0.5 text-foreground", "#1 Inline note" }
                                }
                            }
                        }
                    }
                    div { class: "mt-4 grid grid-cols-2 gap-2",
                        div { class: "rounded-lg border border-border-subtle bg-background p-2.5",
                            div { class: "font-mono text-[10px] font-medium text-foreground", "Motion Curve" }
                            svg {
                                view_box: "0 0 120 44",
                                class: "mt-1.5 h-10 w-full text-foreground",
                                fill: "none",
                                path { d: "M6 38 L114 38", stroke: "currentColor", stroke_opacity: "0.18", stroke_width: "1" }
                                path { d: "M6 38 C 30 38, 42 6, 114 6", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round" }
                                circle { cx: "6", cy: "38", r: "2.5", fill: "currentColor" }
                                circle { cx: "114", cy: "6", r: "2.5", fill: "currentColor" }
                            }
                            div { class: "font-mono text-[9px] text-muted-foreground", "cubic-bezier(0.22, 1, 0.36, 1)" }
                        }
                        div { class: "rounded-lg border border-border-subtle bg-background p-2.5",
                            div { class: "font-mono text-[10px] font-medium text-foreground", "Focus & Density" }
                            div { class: "mt-2 flex items-center gap-2",
                                span { class: "inline-flex h-8 items-center rounded-md border border-control-border bg-control-bg px-2.5 text-[11px] font-medium text-foreground ring-2 ring-ring ring-offset-2 ring-offset-background",
                                    "32px · :focus-visible"
                                }
                            }
                            div { class: "mt-1.5 font-mono text-[9px] text-muted-foreground", "--control-height: 2rem" }
                        }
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
