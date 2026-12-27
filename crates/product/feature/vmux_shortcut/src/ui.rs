#![allow(non_snake_case)]

use crate::{
    RebindShortcutRequest, ResetAllShortcutsRequest, ShortcutCollectionViewRequest,
    ShortcutProbePressRequest, ShortcutProbeStatus, ShortcutRebindTargetRequest, ShortcutStroke,
    ShortcutUiState,
};
use dioxus::prelude::*;
use probe::ShortcutProbeBar;
use row::ShortcutEntryView;
use vmux_ecs::CollectionView;
use vmux_ui::components::badge::{Badge, BadgeSize, BadgeTone};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::collection_toolbar::CollectionToolbar;
use vmux_ui::components::empty_state::EmptyState;
use vmux_ui::components::page::{PageContent, PageShell};
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::primitives::{Column, Divider, Row, ScrollView, Text};
use vmux_ui::surface::{
    SemanticTone, SurfaceInsets, SurfaceKeyCode, SurfaceKeyEvent, SurfaceRole, SurfaceSize,
};

mod probe;
mod row;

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
    let collection_view = state.collection_view;
    let probe_sequence = state.probe_sequence;
    let probe_status = state.probe_status;
    let groups = state.groups;
    let recording_target = state.recording_target;
    let keydown_target = recording_target.clone();
    let subtitle = translate_with(
        "shortcuts-count",
        &[(
            "count",
            TranslationValue::Number(state.shortcut_count as i64),
        )],
    );
    let conflicts_label = (!state.conflicts.is_empty()).then(|| {
        translate_with(
            "shortcuts-conflicts-count",
            &[(
                "count",
                TranslationValue::Number(state.conflicts.len() as i64),
            )],
        )
    });
    let customized_count = state.customized_count;
    let trailing = rsx! {
        Badge {
            tone: Some(BadgeTone::Neutral),
            size: BadgeSize::Xs,
            "{subtitle}"
        }
        if let Some(conflicts) = conflicts_label {
            Badge {
                tone: Some(BadgeTone::Destructive),
                size: BadgeSize::Xs,
                "{conflicts}"
            }
        }
        if customized_count > 0 {
            Button {
                id: "shortcuts-reset-all",
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Xs,
                on_press: move |()| {
                    let _ = send(&ResetAllShortcutsRequest);
                },
                {translate("shortcuts-reset-all")}
            }
        }
        Button {
            id: "shortcuts-view-list",
            variant: ButtonVariant::Ghost,
            size: ButtonSize::Xs,
            active: collection_view == CollectionView::List,
            on_press: move |()| {
                let _ = send(&ShortcutCollectionViewRequest {
                    view: CollectionView::List,
                });
            },
            {translate("tools-view-list")}
        }
        Button {
            id: "shortcuts-view-grid",
            variant: ButtonVariant::Ghost,
            size: ButtonSize::Xs,
            active: collection_view == CollectionView::Grid,
            on_press: move |()| {
                let _ = send(&ShortcutCollectionViewRequest {
                    view: CollectionView::Grid,
                });
            },
            {translate("tools-view-grid")}
        }
    };

    rsx! {
        PageShell {
            id: "shortcuts-page",
            focusable: true,
            on_key: move |event: SurfaceKeyEvent| {
                if event.code == SurfaceKeyCode::Tab
                    && !event.modifiers.ctrl
                    && !event.modifiers.alt
                    && !event.modifiers.super_key
                {
                    return;
                }
                if event.repeat {
                    return;
                }
                let Ok(stroke) = ShortcutStroke::try_from(&event) else {
                    return;
                };
                if let Some(target) = keydown_target.clone() {
                    if stroke.code == "Escape"
                        && !stroke.ctrl
                        && !stroke.shift
                        && !stroke.alt
                        && !stroke.super_key
                    {
                        let _ = send(&ShortcutRebindTargetRequest { target: None });
                        return;
                    }
                    let _ = send(&RebindShortcutRequest {
                        command_id: target.command_id,
                        strokes: vec![stroke],
                        scope: target.scope,
                    });
                    return;
                }
                let _ = send(&ShortcutProbePressRequest { stroke });
            },
            CollectionToolbar {
                toolbar_label: translate("shortcuts-title"),
                trailing: Some(trailing),
            }
            PageContent {
                Column {
                    width: SurfaceSize::Fill,
                    height: SurfaceSize::Fill,
                    flex_grow: 1.0,
                    gap: 1,
                    ShortcutProbeBar {
                        probe_sequence,
                        probe_status: probe_status.clone(),
                    }
                    ScrollView {
                        id: Some("shortcuts-list".to_string()),
                        width: SurfaceSize::Fill,
                        height: SurfaceSize::Fill,
                        flex_grow: 1.0,
                        role: SurfaceRole::Surface,
                        if groups.is_empty() {
                            EmptyState {
                                title: if matches!(probe_status, ShortcutProbeStatus::Miss) {
                                    translate("shortcuts-no-match")
                                } else {
                                    translate("shortcuts-empty")
                                },
                            }
                        } else {
                            for group in groups {
                                Column {
                                    key: "{group.name}",
                                    width: SurfaceSize::Fill,
                                    gap: 1,
                                    class: "mb-4".to_string(),
                                    Row {
                                        width: SurfaceSize::Fill,
                                        role: SurfaceRole::Header,
                                        padding: SurfaceInsets::from((1, 0)),
                                        gap: 1,
                                        Text {
                                            text: group.name,
                                            tone: SemanticTone::Muted,
                                            bold: true,
                                            class: "text-xs uppercase tracking-wider".to_string(),
                                        }
                                        Badge {
                                            tone: Some(BadgeTone::Neutral),
                                            size: BadgeSize::Xs,
                                            "{group.entries.len()}"
                                        }
                                    }
                                    Divider {}
                                    for entry in group.entries {
                                        ShortcutEntryView {
                                            key: "{entry.id}",
                                            entry,
                                            recording_target: recording_target.clone(),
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

impl TryFrom<&SurfaceKeyEvent> for ShortcutStroke {
    type Error = ();

    fn try_from(event: &SurfaceKeyEvent) -> Result<Self, Self::Error> {
        let (label, code) = match &event.code {
            SurfaceKeyCode::Down => ("↓".to_string(), "ArrowDown".to_string()),
            SurfaceKeyCode::Left => ("←".to_string(), "ArrowLeft".to_string()),
            SurfaceKeyCode::Right => ("→".to_string(), "ArrowRight".to_string()),
            SurfaceKeyCode::Up => ("↑".to_string(), "ArrowUp".to_string()),
            SurfaceKeyCode::Backspace => ("⌫".to_string(), "Backspace".to_string()),
            SurfaceKeyCode::Delete => ("⌦".to_string(), "Delete".to_string()),
            SurfaceKeyCode::Enter => ("↩".to_string(), "Enter".to_string()),
            SurfaceKeyCode::Escape => ("Esc".to_string(), "Escape".to_string()),
            SurfaceKeyCode::Tab | SurfaceKeyCode::BackTab => ("⇥".to_string(), "Tab".to_string()),
            SurfaceKeyCode::Home => ("Home".to_string(), "Home".to_string()),
            SurfaceKeyCode::End => ("End".to_string(), "End".to_string()),
            SurfaceKeyCode::PageUp => ("PgUp".to_string(), "PageUp".to_string()),
            SurfaceKeyCode::PageDown => ("PgDn".to_string(), "PageDown".to_string()),
            SurfaceKeyCode::Function(n) => (format!("F{n}"), format!("F{n}")),
            SurfaceKeyCode::Char(' ') => ("Space".to_string(), "Space".to_string()),
            SurfaceKeyCode::Char(ch) if ch.is_ascii_alphabetic() => {
                let upper = ch.to_ascii_uppercase();
                (upper.to_string(), format!("Key{upper}"))
            }
            SurfaceKeyCode::Char(ch) if ch.is_ascii_digit() => {
                (ch.to_string(), format!("Digit{ch}"))
            }
            SurfaceKeyCode::Char(ch) => (ch.to_uppercase().to_string(), ch.to_string()),
            SurfaceKeyCode::Unknown(raw) => {
                if matches!(
                    raw.as_str(),
                    "Shift" | "Control" | "Alt" | "Meta" | "OS" | "Fn" | "CapsLock"
                ) {
                    return Err(());
                }
                (raw.to_uppercase(), raw.clone())
            }
        };
        Ok(Self {
            label,
            code,
            ctrl: event.modifiers.ctrl,
            shift: event.modifiers.shift,
            alt: event.modifiers.alt,
            super_key: event.modifiers.super_key,
        })
    }
}
