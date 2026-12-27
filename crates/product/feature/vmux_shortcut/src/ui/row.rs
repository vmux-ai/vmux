#![allow(non_snake_case)]

use crate::{
    ClearShortcutRequest, ResetShortcutRequest, ShortcutEntry, ShortcutRebindTarget,
    ShortcutRebindTargetRequest,
};
use dioxus::prelude::*;
use vmux_ui::components::badge::{Badge, BadgeSize, BadgeTone};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::list_item::ListItem;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::primitives::{Row, Text};
use vmux_ui::surface::SemanticTone;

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
        entry.default_chord.as_deref().map(|chord| {
            translate_with(
                "shortcuts-default",
                &[("chord", TranslationValue::String(chord))],
            )
        })
    } else {
        None
    };
    let conflict_meta = (!entry.conflicts.is_empty()).then(|| {
        entry
            .conflicts
            .iter()
            .map(|conflict| {
                translate_with(
                    "shortcuts-conflict",
                    &[("command", TranslationValue::String(&conflict.command_id))],
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    });
    let entry_id = entry.id.clone();
    let command_id_rebind = entry.id.clone();
    let scope_rebind = primary_scope.clone();
    let command_id_clear = entry.id.clone();
    let scope_clear = primary_scope.clone();
    let command_id_reset = entry.id;
    let scope_reset = primary_scope;
    let has_shortcuts = !entry.shortcuts.is_empty();
    let is_customized = entry.is_customized;

    let trailing = rsx! {
        Row {
            gap: 1,
            if is_recording {
                Badge {
                    tone: Some(BadgeTone::Primary),
                    size: BadgeSize::Xs,
                    {translate("shortcuts-recording")}
                }
                Button {
                    id: format!("shortcut-cancel-{entry_id}"),
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Xs,
                    on_press: move |()| {
                        let _ = send(&ShortcutRebindTargetRequest { target: None });
                    },
                    {translate("shortcuts-cancel")}
                }
            } else {
                if entry.shortcuts.is_empty() {
                    Badge {
                        tone: Some(BadgeTone::Neutral),
                        size: BadgeSize::Xs,
                        {translate("shortcuts-unbound")}
                    }
                } else {
                    for (shortcut_index, shortcut) in entry.shortcuts.iter().enumerate() {
                        Row {
                            key: "{shortcut_index}",
                            gap: 1,
                            for (stroke_index, stroke) in shortcut.strokes.iter().enumerate() {
                                if stroke_index > 0 {
                                    Text {
                                        text: "›".to_string(),
                                        tone: SemanticTone::Muted,
                                        dim: true,
                                    }
                                }
                                ShortcutKeycaps {
                                    stroke: stroke.clone(),
                                    emphasized: shortcut.emphasized,
                                }
                            }
                        }
                    }
                }
                Button {
                    id: format!("shortcut-rebind-{entry_id}"),
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Xs,
                    on_press: move |()| {
                        let _ = send(&ShortcutRebindTargetRequest {
                            target: Some(ShortcutRebindTarget {
                                command_id: command_id_rebind.clone(),
                                scope: scope_rebind.clone(),
                            }),
                        });
                    },
                    {translate("shortcuts-rebind")}
                }
                if has_shortcuts {
                    Button {
                        id: format!("shortcut-unbind-{entry_id}"),
                        variant: ButtonVariant::Destructive,
                        size: ButtonSize::Xs,
                        on_press: move |()| {
                            let _ = send(&ClearShortcutRequest {
                                command_id: command_id_clear.clone(),
                                scope: scope_clear.clone(),
                            });
                        },
                        {translate("shortcuts-unbind")}
                    }
                }
                if is_customized {
                    Button {
                        id: format!("shortcut-reset-{entry_id}"),
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Xs,
                        on_press: move |()| {
                            let _ = send(&ResetShortcutRequest {
                                command_id: command_id_reset.clone(),
                                scope: scope_reset.clone(),
                            });
                        },
                        {translate("shortcuts-reset")}
                    }
                }
            }
        }
    };

    rsx! {
        ListItem {
            id: Some(format!("shortcut-row-{entry_id}")),
            title: entry.name,
            subtitle,
            meta: conflict_meta,
            selected,
            trailing: Some(trailing),
        }
    }
}
