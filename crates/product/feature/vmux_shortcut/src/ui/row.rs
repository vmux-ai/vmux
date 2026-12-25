#![allow(non_snake_case)]

use crate::{
    ClearShortcutRequest, ResetShortcutRequest, ShortcutEntry, ShortcutRebindTarget,
    ShortcutRebindTargetRequest,
};
use dioxus::prelude::*;
use vmux_ui::components::manager::ManagerRow;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use super::probe::ShortcutKeycaps;

#[component]
pub(super) fn ShortcutEntryView(
    entry: ShortcutEntry,
    recording_target: Option<ShortcutRebindTarget>,
) -> Element {
    let selected = entry.shortcuts.iter().any(|shortcut| shortcut.emphasized);
    let primary_scope = entry
        .shortcuts
        .first()
        .and_then(|shortcut| shortcut.contexts.first())
        .cloned();
    let is_recording = recording_target
        .as_ref()
        .is_some_and(|target| target.command_id == entry.id);
    let subtitle = if entry.is_customized {
        entry
            .default_chord
            .as_deref()
            .map(|chord| {
                translate_with(
                    "shortcuts-default",
                    &[("chord", TranslationValue::String(chord))],
                )
            })
            .unwrap_or_default()
    } else {
        String::new()
    };
    let command_id_rebind = entry.id.clone();
    let scope_rebind = primary_scope.clone();
    let command_id_clear = entry.id.clone();
    let scope_clear = primary_scope.clone();
    let command_id_reset = entry.id.clone();
    let scope_reset = primary_scope;
    let has_shortcuts = !entry.shortcuts.is_empty();
    let is_customized = entry.is_customized;
    let conflicts = entry.conflicts.clone();

    rsx! {
        ManagerRow {
            icon: rsx! {},
            title: entry.name,
            subtitle,
            meta: rsx! {
                if !conflicts.is_empty() {
                    div { class: "flex flex-wrap items-center gap-1.5 pt-0.5",
                        for (index, conflict) in conflicts.into_iter().enumerate() {
                            span {
                                key: "{index}:{conflict.command_id}",
                                class: "inline-flex items-center gap-1 rounded bg-destructive/15 px-1.5 py-0.5 text-[10px] font-medium text-destructive",
                                LineIconView { icon: LineIcon::AlertCircle, class: "size-3".to_string() }
                                {translate_with(
                                    "shortcuts-conflict",
                                    &[("command", TranslationValue::String(&conflict.command_id))],
                                )}
                            }
                        }
                    }
                }
            },
            show_icon: false,
            selected,
            actions: rsx! {
                div { class: "flex max-w-full shrink-0 items-center gap-2",
                    if is_recording {
                        div { class: "inline-flex items-center gap-1.5",
                            span {
                                class: "inline-flex h-7 items-center rounded-md border border-primary/60 bg-primary/10 px-2.5 text-[11px] font-medium text-primary",
                                {translate("shortcuts-recording")}
                            }
                            button {
                                r#type: "button",
                                tabindex: "-1",
                                class: "inline-flex h-7 shrink-0 items-center gap-1 rounded-md border border-border/70 bg-card/80 px-2 text-[10px] font-medium text-muted-foreground transition-colors hover:border-foreground/25 hover:bg-foreground/[0.06] hover:text-foreground",
                                onpointerdown: move |event| event.prevent_default(),
                                onclick: move |event| {
                                    event.stop_propagation();
                                    let _ = send(&ShortcutRebindTargetRequest { target: None });
                                },
                                {translate("shortcuts-cancel")}
                            }
                        }
                    } else {
                        div { class: "flex flex-col items-end gap-1",
                            if entry.shortcuts.is_empty() {
                                span { class: "rounded border border-dashed border-border/80 px-2 py-0.5 text-[10px] font-medium text-muted-foreground",
                                    {translate("shortcuts-unbound")}
                                }
                            } else {
                                for (shortcut_index, shortcut) in entry.shortcuts.iter().enumerate() {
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
                        div { class: "inline-flex items-center gap-1",
                            button {
                                r#type: "button",
                                tabindex: "-1",
                                title: translate("shortcuts-rebind"),
                                aria_label: translate("shortcuts-rebind"),
                                class: "inline-flex h-7 shrink-0 items-center gap-1 rounded-md border border-border/70 bg-card/80 px-2 text-[10px] font-medium text-muted-foreground transition-colors hover:border-foreground/25 hover:bg-foreground/[0.06] hover:text-foreground",
                                onpointerdown: move |event| event.prevent_default(),
                                onclick: move |event| {
                                    event.stop_propagation();
                                    let _ = send(&ShortcutRebindTargetRequest {
                                        target: Some(ShortcutRebindTarget {
                                            command_id: command_id_rebind.clone(),
                                            scope: scope_rebind.clone(),
                                        }),
                                    });
                                },
                                LineIconView { icon: LineIcon::Pencil, class: "size-3".to_string() }
                            }
                            if has_shortcuts {
                                button {
                                    r#type: "button",
                                    tabindex: "-1",
                                    title: translate("shortcuts-unbind"),
                                    aria_label: translate("shortcuts-unbind"),
                                    class: "inline-flex h-7 shrink-0 items-center gap-1 rounded-md border border-border/70 bg-card/80 px-2 text-[10px] font-medium text-muted-foreground transition-colors hover:border-foreground/25 hover:bg-foreground/[0.06] hover:text-foreground",
                                    onpointerdown: move |event| event.prevent_default(),
                                    onclick: move |event| {
                                        event.stop_propagation();
                                        let _ = send(&ClearShortcutRequest {
                                            command_id: command_id_clear.clone(),
                                            scope: scope_clear.clone(),
                                        });
                                    },
                                    LineIconView { icon: LineIcon::X, class: "size-3".to_string() }
                                }
                            }
                            if is_customized {
                                button {
                                    r#type: "button",
                                    tabindex: "-1",
                                    title: translate("shortcuts-reset"),
                                    aria_label: translate("shortcuts-reset"),
                                    class: "inline-flex h-7 shrink-0 items-center gap-1 rounded-md border border-border/70 bg-card/80 px-2 text-[10px] font-medium text-muted-foreground transition-colors hover:border-foreground/25 hover:bg-foreground/[0.06] hover:text-foreground",
                                    onpointerdown: move |event| event.prevent_default(),
                                    onclick: move |event| {
                                        event.stop_propagation();
                                        let _ = send(&ResetShortcutRequest {
                                            command_id: command_id_reset.clone(),
                                            scope: scope_reset.clone(),
                                        });
                                    },
                                    LineIconView { icon: LineIcon::RotateCcw, class: "size-3".to_string() }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
