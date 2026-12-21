#![allow(non_snake_case)]

use crate::{
    ShortcutCollectionViewRequest, ShortcutEntry, ShortcutProbeClearRequest,
    ShortcutProbePressRequest, ShortcutProbeStatus, ShortcutStroke, ShortcutUiState,
};
use dioxus::prelude::*;
use vmux_api::BuiltinIcon;
use vmux_ecs::CollectionView;
use vmux_ui::components::kbd::KeySequence;
use vmux_ui::components::manager::{
    ManagerCollection, ManagerGridSize, ManagerList, ManagerRow, ManagerSection, ManagerView,
};
use vmux_ui::components::page::PageShell;
use vmux_ui::components::page_address::{PageToolbar, ToolbarControl};
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{BuiltinIconView, LineIcon, LineIconView};

#[cfg(feature = "host")]
#[vmux_page::page(
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::ShortcutUiState]
)]
pub(crate) struct ShortcutPage;

#[component]
pub fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<ShortcutUiState>().state;
    let state = state();
    let view = match state.collection_view {
        CollectionView::List => ManagerView::List,
        CollectionView::Grid => ManagerView::Grid,
    };
    let probe_sequence = state.probe_sequence;
    let probe_status = state.probe_status;
    let groups = state.groups;
    let subtitle = translate_with(
        "shortcuts-count",
        &[(
            "count",
            TranslationValue::Number(state.shortcut_count as i64),
        )],
    );
    let mut toolbar = vec![ToolbarControl::badge(subtitle)];
    toolbar.extend(ToolbarControl::view(
        view,
        translate("tools-view-list"),
        translate("tools-view-grid"),
        move |next| {
            let view = match next {
                ManagerView::List => CollectionView::List,
                ManagerView::Grid => CollectionView::Grid,
            };
            let _ = send(&ShortcutCollectionViewRequest { view });
        },
    ));
    rsx! {
        PageShell {
            tabindex: "-1",
            autofocus: true,
            onkeydown: move |event: KeyboardEvent| {
                let modifiers = event.modifiers();
                if event.code().to_string() == "Tab"
                    && !modifiers.ctrl()
                    && !modifiers.alt()
                    && !modifiers.meta()
                {
                    return;
                }
                event.prevent_default();
                event.stop_propagation();
                if event.is_auto_repeating() {
                    return;
                }
                let Some(stroke) = KeyboardStroke::decode(&event) else {
                    return;
                };
                let _ = send(&ShortcutProbePressRequest { stroke });
            },
            PageToolbar {
                controls: toolbar,
            }
            ManagerList {
                div {
                    class: "mb-3 flex min-h-12 w-full items-center gap-3 rounded-lg border border-border/60 bg-card/55 px-3 py-2",
                    aria_label: translate("shortcuts-try-title"),
                    span { class: "flex min-w-0 items-center gap-2 text-xs font-medium text-muted-foreground",
                        span { class: "flex size-6 shrink-0 items-center justify-center text-muted-foreground/80",
                            BuiltinIconView {
                                icon: BuiltinIcon::Keyboard,
                                class: "h-4 w-4".to_string(),
                            }
                        }
                        span { class: "hidden sm:inline", {translate("shortcuts-try-title")} }
                    }
                    div { class: "flex min-w-0 flex-1 items-center justify-center gap-3",
                        if probe_sequence.is_empty() {
                            span { class: "truncate text-sm text-foreground/70", {translate("shortcuts-try-hint")} }
                        } else {
                            ShortcutSequence { strokes: probe_sequence.clone() }
                        }
                        if !probe_sequence.is_empty() {
                            ShortcutProbeLabel { status: probe_status.clone() }
                        }
                    }
                    if !probe_sequence.is_empty() {
                        button {
                            r#type: "button",
                            tabindex: "-1",
                            class: "inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md border border-border/70 bg-card/80 px-2 text-[10px] font-medium text-muted-foreground transition-colors hover:border-foreground/25 hover:bg-foreground/[0.06] hover:text-foreground",
                            onpointerdown: move |event| event.prevent_default(),
                            onclick: move |event| {
                                event.stop_propagation();
                                let _ = send(&ShortcutProbeClearRequest);
                            },
                            LineIconView { icon: LineIcon::RotateCcw, class: "size-3".to_string() }
                            {translate("shortcuts-clear")}
                        }
                    }
                }
                if groups.is_empty() {
                    div { class: "flex min-h-40 items-center justify-center rounded-lg border border-border/60 bg-card/45 text-sm text-muted-foreground",
                        if matches!(probe_status, ShortcutProbeStatus::Miss) {
                            {translate("shortcuts-no-match")}
                        } else {
                            {translate("shortcuts-empty")}
                        }
                    }
                } else {
                    for group in groups {
                        ManagerSection {
                            key: "{group.name}",
                            label: group.name,
                            count: group.entries.len(),
                            ManagerCollection {
                                view,
                                grid_size: ManagerGridSize::Comfortable,
                                for entry in group.entries {
                                    ShortcutEntryView {
                                        key: "{entry.id}",
                                        entry,
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

struct KeyboardStroke;

impl KeyboardStroke {
    fn decode(event: &KeyboardEvent) -> Option<ShortcutStroke> {
        let key = event.key().to_string();
        if matches!(
            key.as_str(),
            "Shift" | "Control" | "Alt" | "Meta" | "OS" | "Fn" | "CapsLock"
        ) {
            return None;
        }
        let code = event.code().to_string();
        let modifiers = event.modifiers();
        Some(ShortcutStroke {
            label: Self::label_for(&code, &key),
            code,
            ctrl: modifiers.ctrl(),
            shift: modifiers.shift(),
            alt: modifiers.alt(),
            super_key: modifiers.meta(),
        })
    }

    fn label_for(code: &str, key: &str) -> String {
        match code {
            "ArrowDown" => "↓".to_string(),
            "ArrowLeft" => "←".to_string(),
            "ArrowRight" => "→".to_string(),
            "ArrowUp" => "↑".to_string(),
            "Backspace" => "⌫".to_string(),
            "Delete" => "⌦".to_string(),
            "Enter" => "↩".to_string(),
            "Escape" => "Esc".to_string(),
            "Space" => "Space".to_string(),
            "Tab" => "⇥".to_string(),
            _ => code
                .strip_prefix("Key")
                .or_else(|| code.strip_prefix("Digit"))
                .map(str::to_string)
                .unwrap_or_else(|| key.to_uppercase()),
        }
    }
}

#[component]
fn ShortcutProbeLabel(status: ShortcutProbeStatus) -> Element {
    let (label, tone) = match status {
        ShortcutProbeStatus::Idle => (translate("shortcuts-try-hint"), "text-muted-foreground"),
        ShortcutProbeStatus::Pending => (translate("shortcuts-waiting"), "text-muted-foreground"),
        ShortcutProbeStatus::Match(names) => {
            let commands = names.join(", ");
            (
                translate_with(
                    "shortcuts-triggered",
                    &[("action", TranslationValue::String(&commands))],
                ),
                "text-foreground",
            )
        }
        ShortcutProbeStatus::Contextual(labels) => (labels.join(", "), "text-foreground/80"),
        ShortcutProbeStatus::Miss => (translate("shortcuts-no-match"), "text-destructive"),
    };
    rsx! {
        span { class: "min-w-0 truncate text-xs font-medium {tone}", "{label}" }
    }
}

#[component]
fn ShortcutEntryView(entry: ShortcutEntry) -> Element {
    let selected = entry.shortcuts.iter().any(|shortcut| shortcut.emphasized);
    rsx! {
        ManagerRow {
            icon: rsx! {},
            title: entry.name,
            subtitle: String::new(),
            meta: rsx! {},
            show_icon: false,
            selected,
            actions: rsx! {
                div { class: "flex max-w-full shrink-0 flex-col items-end gap-1",
                for (shortcut_index, shortcut) in entry.shortcuts.iter().enumerate() {
                    {
                        rsx! {
                            span { key: "{shortcut_index}", class: "flex flex-col items-end gap-1",
                                span { class: "inline-flex items-center gap-1",
                                    for (stroke_index, stroke) in shortcut.strokes.iter().enumerate() {
                                        if stroke_index > 0 {
                                            span { class: "px-0.5 text-[11px] text-muted-foreground/55", "›" }
                                        }
                                        ShortcutKeycaps {
                                            stroke: stroke.clone(),
                                            emphasized: shortcut.emphasized,
                                        }
                                    }
                                }
                                if !shortcut.contexts.is_empty() {
                                    span { class: "font-mono text-[9px] text-muted-foreground/65",
                                        {shortcut.contexts.join(" / ")}
                                    }
                                }
                            }
                        }
                    }
                }
                }
            }
        }
    }
}

#[component]
fn ShortcutSequence(strokes: Vec<ShortcutStroke>) -> Element {
    rsx! {
        span { class: "inline-flex items-center gap-1.5",
            for (stroke_index, stroke) in strokes.into_iter().enumerate() {
                if stroke_index > 0 {
                    span { class: "text-xs text-muted-foreground/55", "›" }
                }
                ShortcutKeycaps {
                    stroke,
                    emphasized: true,
                }
            }
        }
    }
}

#[component]
fn ShortcutKeycaps(stroke: ShortcutStroke, emphasized: bool) -> Element {
    let key_class = if emphasized {
        "min-w-6 border border-foreground/25 bg-foreground/[0.08] px-1.5 py-1 text-[11px] text-foreground shadow-[0_1px_0_var(--border)]".to_string()
    } else {
        "min-w-6 border border-border/80 bg-card px-1.5 py-1 text-[11px] text-foreground/85 shadow-[0_1px_0_var(--border)]".to_string()
    };
    let mut keycaps = Vec::new();
    if stroke.ctrl {
        keycaps.push("⌃".to_string());
    }
    if stroke.alt {
        keycaps.push("⌥".to_string());
    }
    if stroke.shift {
        keycaps.push("⇧".to_string());
    }
    if stroke.super_key {
        keycaps.push("⌘".to_string());
    }
    keycaps.push(stroke.label);
    rsx! {
        KeySequence {
            keys: keycaps,
            emphasized,
            key_class,
        }
    }
}
