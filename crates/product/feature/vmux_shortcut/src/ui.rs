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
use vmux_ui::components::manager::{
    ManagerCollection, ManagerGridSize, ManagerList, ManagerSection, ManagerView,
};
use vmux_ui::components::page::PageShell;
use vmux_ui::components::page_address::{PageToolbar, ToolbarControl};
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::LineIcon;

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
    let view = match state.collection_view {
        CollectionView::List => ManagerView::List,
        CollectionView::Grid => ManagerView::Grid,
    };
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
    let mut toolbar = vec![ToolbarControl::badge(subtitle)];
    if !state.conflicts.is_empty() {
        let conflicts_label = translate_with(
            "shortcuts-conflicts-count",
            &[(
                "count",
                TranslationValue::Number(state.conflicts.len() as i64),
            )],
        );
        toolbar.push(ToolbarControl::badge(conflicts_label));
    }
    if state.customized_count > 0 {
        toolbar.push(
            ToolbarControl::button(translate("shortcuts-reset-all"), move |_| {
                let _ = send(&ResetAllShortcutsRequest);
            })
            .icon(LineIcon::RotateCcw)
            .text(),
        );
    }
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
            PageToolbar {
                controls: toolbar,
            }
            ManagerList {
                ShortcutProbeBar {
                    probe_sequence,
                    probe_status: probe_status.clone(),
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

impl TryFrom<&KeyboardEvent> for ShortcutStroke {
    type Error = ();

    fn try_from(event: &KeyboardEvent) -> Result<Self, Self::Error> {
        let key = event.key().to_string();
        if matches!(
            key.as_str(),
            "Shift" | "Control" | "Alt" | "Meta" | "OS" | "Fn" | "CapsLock"
        ) {
            return Err(());
        }
        let code = event.code().to_string();
        let modifiers = event.modifiers();
        let label = match code.as_str() {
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
        };
        Ok(Self {
            label,
            code,
            ctrl: modifiers.ctrl(),
            shift: modifiers.shift(),
            alt: modifiers.alt(),
            super_key: modifiers.meta(),
        })
    }
}
