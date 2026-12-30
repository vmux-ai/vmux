use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::combobox::{Combobox, ComboboxItem};
use vmux_ui::components::context_menu::{
    ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger,
};
use vmux_ui::components::drawer::{Drawer, DrawerSide};
use vmux_ui::components::hover_card::{HoverCard, HoverCardPlacement};
use vmux_ui::components::markdown_view::MarkdownView;
use vmux_ui::components::meter::{Meter, Spinner, SpinnerSize};
use vmux_ui::components::number_field::NumberField;
use vmux_ui::components::scroll_area::ScrollArea;
use vmux_ui::components::slider::Slider;
use vmux_ui::components::tag::{Tag, TagTone};
use vmux_ui::components::toggle_group::{Toggle, ToggleGroup, ToggleOption};
use vmux_ui::icon::LineIcon;

use super::ShowcaseSection;

const CODE_DRAWER: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::drawer::{Drawer, DrawerSide};

#[component]
fn InspectorDrawer() -> Element {
    let mut open = use_signal(|| false);
    rsx! {
        Drawer {
            open: open(),
            side: DrawerSide::Right,
            title: "Workspace Inspector".into(),
            description: "Slide-in overlay with FocusTrap and exit animation.".into(),
            on_open_change: move |next| open.set(next),
            "Drawer content"
        }
    }
}"#;

const CODE_COMBOBOX: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::combobox::{Combobox, ComboboxItem};

#[component]
fn TagCombobox() -> Element {
    let mut selected = use_signal(|| vec!["rust".to_string()]);
    let items = vec![
        ComboboxItem {
            value: "rust".into(),
            label: "Rust".into(),
            ..ComboboxItem::default()
        },
        ComboboxItem {
            value: "bevy".into(),
            label: "Bevy ECS".into(),
            ..ComboboxItem::default()
        },
        ComboboxItem {
            value: "dioxus".into(),
            label: "Dioxus".into(),
            ..ComboboxItem::default()
        },
    ];
    rsx! {
        Combobox {
            multiple: true,
            items,
            selected: selected(),
            on_change: move |next| selected.set(next),
        }
    }
}"#;

const CODE_NUMBER_FIELD: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::number_field::NumberField;

#[component]
fn FontSizeField() -> Element {
    let mut size = use_signal(|| 14.0_f64);
    rsx! {
        NumberField {
            aria_label: "Font size".into(),
            value: size(),
            min: 8.0,
            max: 32.0,
            step: 1.0,
            unit: "px".into(),
            on_change: move |next| size.set(next),
        }
    }
}"#;

const CODE_TOGGLE_GROUP: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::toggle_group::{ToggleGroup, ToggleOption};

#[component]
fn FormatToggles() -> Element {
    let mut formats = use_signal(|| vec!["bold".to_string()]);
    let items = vec![
        ToggleOption {
            value: "bold".into(),
            label: "B".into(),
            ..ToggleOption::default()
        },
        ToggleOption {
            value: "italic".into(),
            label: "I".into(),
            ..ToggleOption::default()
        },
        ToggleOption {
            value: "code".into(),
            label: "</>".into(),
            ..ToggleOption::default()
        },
    ];
    rsx! {
        ToggleGroup {
            multiple: true,
            items,
            pressed_values: formats(),
            on_change: move |next| formats.set(next),
        }
    }
}"#;

const CODE_HOVER_CARD: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::hover_card::{HoverCard, HoverCardPlacement};

#[component]
fn MaintainerCard() -> Element {
    rsx! {
        HoverCard {
            placement: HoverCardPlacement::Top,
            trigger: rsx! { span { tabindex: "0", class: "underline", "@vmux-ai" } },
            "Rich preview card that stays open while hovered."
        }
    }
}"#;

const CODE_SCROLL_AREA: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::scroll_area::ScrollArea;

#[component]
fn ScrollableList() -> Element {
    rsx! {
        ScrollArea {
            class: "h-40".into(),
            "Consistent hover-reveal scrollbars across macOS, Linux, and Windows."
        }
    }
}"#;

const CODE_TAG: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::tag::{Tag, TagTone};

#[component]
fn ActiveTags() -> Element {
    let mut tags = use_signal(|| vec!["Rust".to_string(), "Bevy ECS".to_string()]);
    rsx! {
        for label in tags() {
            Tag {
                key: "{label}",
                label: label.clone(),
                tone: TagTone::Info,
                on_remove: move |_| tags.with_mut(|list| list.retain(|item| item != &label)),
            }
        }
    }
}"#;

const CODE_METER: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::meter::{Meter, Spinner, SpinnerSize};

#[component]
fn QuotaMeter() -> Element {
    rsx! {
        Meter {
            value: 78.0,
            label: "Quota".into(),
            value_text: "78%".into(),
            warning_threshold: Some(75.0),
            danger_threshold: Some(90.0),
        }
        Spinner { size: SpinnerSize::Md }
    }
}"#;

const CODE_CONTEXT_MENU: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::context_menu::{
    ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger,
};

#[component]
fn RouteContextMenu() -> Element {
    let mut last_action = use_signal(String::new);
    rsx! {
        ContextMenu {
            ContextMenuTrigger { div { "Right-click anywhere here" } }
            ContextMenuContent {
                ContextMenuItem {
                    value: "copy",
                    on_select: move |action| last_action.set(action),
                    "Copy route"
                }
            }
        }
    }
}"#;

const CODE_MARKDOWN_VIEW: &str = r###"use dioxus::prelude::*;
use vmux_ui::components::markdown_view::MarkdownView;

#[component]
fn ReleaseNotes() -> Element {
    rsx! {
        MarkdownView {
            source: "## Release Notes\n\n- Pure-data ECS primitives".into(),
        }
    }
}"###;

#[component]
pub(super) fn ParityAdvancedSections() -> Element {
    let mut drawer_open = use_signal(|| false);
    let mut drawer_side = use_signal(|| DrawerSide::Right);
    let mut combo_selected = use_signal(|| vec!["rust".to_string(), "bevy".to_string()]);
    let mut font_size = use_signal(|| 14.0_f64);
    let mut single_toggle = use_signal(|| true);
    let mut toggle_values = use_signal(|| vec!["bold".to_string()]);
    let mut toggle_multi = use_signal(|| true);
    let mut tags = use_signal(|| {
        vec![
            ("rust", "Rust", TagTone::Primary),
            ("ecs", "Bevy ECS", TagTone::Info),
            ("wcag", "WCAG AA", TagTone::Success),
            ("beta", "Preview", TagTone::Warning),
            ("breaking", "Deprecated", TagTone::Destructive),
        ]
    });
    let mut meter_val = use_signal(|| 78.0_f64);
    let mut ctx_last = use_signal(|| "right-click box".to_string());

    let combo_items = vec![
        ComboboxItem {
            value: "rust".into(),
            label: "Rust".into(),
            secondary: Some("Systems & WASM".into()),
            ..ComboboxItem::default()
        },
        ComboboxItem {
            value: "bevy".into(),
            label: "Bevy ECS".into(),
            secondary: Some("Pure-data state".into()),
            ..ComboboxItem::default()
        },
        ComboboxItem {
            value: "dioxus".into(),
            label: "Dioxus".into(),
            secondary: Some("Desktop, Web, Mobile".into()),
            ..ComboboxItem::default()
        },
        ComboboxItem {
            value: "tailwind".into(),
            label: "Tailwind v4".into(),
            secondary: Some("OKLCH tokens".into()),
            ..ComboboxItem::default()
        },
        ComboboxItem {
            value: "tui".into(),
            label: "vmux_ui::tui".into(),
            secondary: Some("Terminal renderer".into()),
            ..ComboboxItem::default()
        },
    ];

    rsx! {
        ShowcaseSection {
            slug: "drawer",
            category: "Controls",
            title: "Drawer",
            description: "Four-side slide-in modal overlay with `use_presence` enter/exit transitions, Tab `FocusTrap`, and scroll locking.",
            code: CODE_DRAWER,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "flex flex-wrap items-center justify-between gap-4 px-6 py-8",
                        Button { variant: ButtonVariant::Primary, onclick: move |_| drawer_open.set(true), "Open Drawer" }
                        span { class: "font-mono text-xs text-text-faint", "side: {drawer_side():?}" }
                    }
                    div { class: "flex flex-wrap items-center gap-1.5 border-t border-border px-5 py-3 text-xs",
                        span { class: "font-mono text-[11px] text-text-faint", "side" }
                        for (label, val) in [("right", DrawerSide::Right), ("left", DrawerSide::Left), ("bottom", DrawerSide::Bottom), ("top", DrawerSide::Top)] {
                            Button {
                                key: "dr-{label}",
                                variant: if drawer_side() == val { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                onclick: move |_| drawer_side.set(val),
                                "{label}"
                            }
                        }
                    }
                    Drawer {
                        open: drawer_open(),
                        side: drawer_side(),
                        title: "Workspace Inspector".to_string(),
                        description: "Slide-in overlay with FocusTrap and smooth enter/exit presence.".to_string(),
                        on_open_change: move |next| drawer_open.set(next),
                        div { class: "space-y-3 text-xs text-muted-foreground",
                            p { "Press Tab to cycle focus inside this drawer, or press Escape / click the backdrop to dismiss with exit animation." }
                            Button { variant: ButtonVariant::Outline, size: ButtonSize::Sm, onclick: move |_| drawer_open.set(false), "Close Drawer" }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "combobox",
            category: "Controls",
            title: "Combobox",
            description: "Searchable single and multi-select combobox with removable chips, keyboard stepping, and Backspace tag removal.",
            code: CODE_COMBOBOX,
            preview: rsx! {
                div { class: "space-y-3 rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "max-w-md",
                        Combobox {
                            multiple: true,
                            items: combo_items,
                            selected: combo_selected(),
                            placeholder: "Filter technologies...".to_string(),
                            on_change: move |next| combo_selected.set(next),
                        }
                    }
                    span { class: "block font-mono text-xs text-text-faint", "selected: {combo_selected().join(\", \")}" }
                }
            },
        }

        ShowcaseSection {
            slug: "number-field",
            category: "Controls",
            title: "NumberField",
            description: "Bounded numeric stepper with `-`/`+` buttons, precision rounding, tabular numerals, and Arrow/PageUp/PageDown/Home/End keyboard support.",
            code: CODE_NUMBER_FIELD,
            preview: rsx! {
                div { class: "flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    NumberField {
                        aria_label: "Editor font size".to_string(),
                        value: font_size(),
                        min: 8.0,
                        max: 32.0,
                        step: 0.5,
                        precision: 1,
                        unit: "px".to_string(),
                        on_change: move |next| font_size.set(next),
                    }
                    span { class: "font-mono text-xs text-text-faint", "value: {font_size():.1}px" }
                }
            },
        }

        ShowcaseSection {
            slug: "toggle-group",
            category: "Controls",
            title: "Toggle & ToggleGroup",
            description: "Pressable toolbar toggle buttons in Single or Multiple selection modes with `aria-pressed` semantics.",
            code: CODE_TOGGLE_GROUP,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "flex flex-wrap items-center gap-4 px-6 py-8",
                        Toggle {
                            pressed: single_toggle(),
                            on_pressed_change: move |v| single_toggle.set(v),
                            if single_toggle() { "Wrap: On" } else { "Wrap: Off" }
                        }
                        ToggleGroup {
                            aria_label: "Text format".to_string(),
                            multiple: toggle_multi(),
                            pressed_values: toggle_values(),
                            on_change: move |next| toggle_values.set(next),
                            items: vec![
                                ToggleOption {
                                    value: "bold".into(),
                                    label: "Bold".into(),
                                    ..ToggleOption::default()
                                },
                                ToggleOption {
                                    value: "italic".into(),
                                    label: "Italic".into(),
                                    ..ToggleOption::default()
                                },
                                ToggleOption {
                                    value: "code".into(),
                                    label: "Code".into(),
                                    icon: Some(LineIcon::Terminal),
                                    ..ToggleOption::default()
                                },
                            ],
                        }
                    }
                    div { class: "flex items-center gap-2 border-t border-border px-5 py-3 text-xs",
                        span { class: "font-mono text-[11px] text-text-faint", "mode" }
                        Button {
                            variant: if !toggle_multi() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| {
                                toggle_multi.set(false);
                                toggle_values.set(vec!["bold".into()]);
                            },
                            "single"
                        }
                        Button {
                            variant: if toggle_multi() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| toggle_multi.set(true),
                            "multiple"
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "hover-card",
            category: "Controls",
            title: "HoverCard",
            description: "Delayed hover preview card with close grace period so pointers can move onto the card content without dismissal.",
            code: CODE_HOVER_CARD,
            preview: rsx! {
                div { class: "flex min-h-32 items-center justify-center rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    HoverCard {
                        placement: HoverCardPlacement::Top,
                        trigger: rsx! {
                            span {
                                tabindex: "0",
                                class: "cursor-pointer rounded-md border border-border bg-card px-3 py-1.5 font-mono text-xs font-medium text-foreground underline decoration-border-strong underline-offset-4 focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                                "@vmux-ai/vmux"
                            }
                        },
                        div { class: "space-y-1.5",
                            div { class: "font-semibold text-foreground", "Vmux Design System" }
                            p { class: "text-muted-foreground", "Pure-data Bevy ECS primitive plugins + thin Dioxus presentation components." }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "scroll-area",
            category: "Controls",
            title: "ScrollArea",
            description: "Cross-platform hover-reveal translucent scrollbar container powered by `--scrollbar-thumb` tokens.",
            code: CODE_SCROLL_AREA,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    ScrollArea { class: "h-40 rounded-xl border border-border bg-card p-3".to_string(),
                        div { class: "space-y-1.5 text-xs text-muted-foreground",
                            for idx in 1..=14 {
                                div { key: "sa-{idx}", class: "flex items-center justify-between rounded-md px-2 py-1 hover:bg-surface-subtle",
                                    span { class: "font-mono text-foreground", "worker-{idx:02}" }
                                    span { "healthy · eu-west-1" }
                                }
                            }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "tag",
            category: "Controls",
            title: "Tag",
            description: "Removable semantic chips across all 6 tone ramps for filters, labels, and multi-select values.",
            code: CODE_TAG,
            preview: rsx! {
                div { class: "flex flex-wrap items-center gap-2 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    for (id, label, tone) in tags() {
                        Tag {
                            key: "tag-{id}",
                            label: label.to_string(),
                            tone,
                            on_remove: move |()| {
                                let mut next = tags();
                                next.retain(|(item_id, _, _)| *item_id != id);
                                tags.set(next);
                            },
                        }
                    }
                    if tags().len() < 5 {
                        Button {
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Xs,
                            onclick: move |_| {
                                tags.set(vec![
                                    ("rust", "Rust", TagTone::Primary),
                                    ("ecs", "Bevy ECS", TagTone::Info),
                                    ("wcag", "WCAG AA", TagTone::Success),
                                    ("beta", "Preview", TagTone::Warning),
                                    ("breaking", "Deprecated", TagTone::Destructive),
                                ]);
                            },
                            "Reset tags"
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "meter",
            category: "Controls",
            title: "Meter & Spinner",
            description: "Threshold-aware `role=\"meter\"` capacity gauge alongside accessible `Spinner` sizes.",
            code: CODE_METER,
            preview: rsx! {
                div { class: "space-y-5 rounded-2xl border border-border bg-surface/60 p-6",
                    Meter {
                        value: meter_val(),
                        min: 0.0,
                        max: 100.0,
                        label: "Cache budget".to_string(),
                        value_text: format!("{:.0}%", meter_val()),
                        warning_threshold: Some(75.0),
                        danger_threshold: Some(90.0),
                    }
                    div { class: "max-w-sm",
                        Slider {
                            aria_label: "Meter level".to_string(),
                            value: meter_val(),
                            min: 0.0,
                            max: 100.0,
                            step: 1.0,
                            show_value: true,
                            unit: "%".to_string(),
                            on_change: move |v| meter_val.set(v),
                        }
                    }
                    div { class: "flex items-center gap-4 border-t border-border-subtle pt-4 text-muted-foreground",
                        Spinner { size: SpinnerSize::Xs }
                        Spinner { size: SpinnerSize::Sm }
                        Spinner { size: SpinnerSize::Md }
                        Spinner { size: SpinnerSize::Lg }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "context-menu",
            category: "Controls",
            title: "ContextMenu",
            description: "Right-click contextual action menu with roving keyboard navigation and viewport-aware placement.",
            code: CODE_CONTEXT_MENU,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    ContextMenu {
                        ContextMenuTrigger {
                            div { class: "flex h-28 items-center justify-center rounded-xl border border-dashed border-border-strong bg-card text-xs text-muted-foreground",
                                "Right-click inside this box · last: {ctx_last()}"
                            }
                        }
                        ContextMenuContent {
                            ContextMenuItem { value: "copy".to_string(), on_select: move |v| ctx_last.set(v), "Copy route" }
                            ContextMenuItem { value: "split".to_string(), on_select: move |v| ctx_last.set(v), "Split right" }
                            ContextMenuItem { value: "pin".to_string(), on_select: move |v| ctx_last.set(v), "Pin pane" }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "markdown-view",
            category: "Controls",
            title: "MarkdownView",
            description: "Theme-aware prose, code fence, table, and blockquote renderer powered by `vmux_markdown`.",
            code: CODE_MARKDOWN_VIEW,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "rounded-xl border border-border bg-card p-5",
                        MarkdownView {
                            source: "### Vmux Design System\n\nBuilt on **12-step OKLCH** tokens and pure-data `vmux_ecs` primitive plugins.\n\n> Zero ad-hoc opacity hacks across Light, Dark, and all 6 presets.".to_string(),
                        }
                    }
                }
            },
        }
    }
}
