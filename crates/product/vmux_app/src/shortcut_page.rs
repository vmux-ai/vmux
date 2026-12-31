#![allow(non_snake_case)]

use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use dioxus::prelude::*;
use vmux_api::address::PageAddressUiState;
use vmux_contract::layout::ViewCaptureBridgePlugin;
use vmux_contract::page_open::{OpenPolicy, OpenRequest};
use vmux_ecs::page::HostedUiPlugin;
use vmux_ecs::{CollectionView, UiEventMessagePlugin, UiStateMapPlugin};
use vmux_manifest::command::MappedCommandPlugin;
use vmux_shortcut::ui::Page;
use vmux_shortcut::{
    CatalogSnapshot, CatalogView, ClearRequest, CollectionViewRequest, Conflict, Group,
    ProbeClearRequest, ProbePressRequest, ProbeStatus, RebindRequest, RebindTarget,
    RebindTargetRequest, ResetAllRequest, ResetRequest, Stroke,
};
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::theme::ThemeUiState;

use crate::plugin::Feature;

#[cfg(test)]
mod tests;

#[vmux_api::ui_event(Eq)]
pub struct ShortcutProbePressRequest {
    pub stroke: Stroke,
}

#[vmux_api::ui_event]
pub struct ShortcutProbeClearRequest;

#[vmux_api::ui_event(Copy, Eq)]
pub struct ShortcutCollectionViewRequest {
    pub view: CollectionView,
}

#[vmux_api::ui_event(Eq)]
pub struct RebindShortcutRequest {
    pub command_id: String,
    pub strokes: Vec<Stroke>,
    #[serde(default)]
    pub scope: Option<String>,
}

#[vmux_api::ui_event(Eq)]
pub struct ClearShortcutRequest {
    pub command_id: String,
    #[serde(default)]
    pub scope: Option<String>,
}

#[vmux_api::ui_event(Eq)]
pub struct ResetShortcutRequest {
    pub command_id: String,
    #[serde(default)]
    pub scope: Option<String>,
}

#[vmux_api::ui_event]
pub struct ResetAllShortcutsRequest;

#[vmux_api::ui_event(Eq)]
pub struct ShortcutRebindTargetRequest {
    pub target: Option<RebindTarget>,
}

#[vmux_api::ui_state(Default)]
pub struct ShortcutUiState {
    pub groups: Vec<Group>,
    pub probe_sequence: Vec<Stroke>,
    pub probe_status: ProbeStatus,
    pub shortcut_count: u32,
    pub collection_view: CollectionView,
    #[serde(default)]
    pub conflicts: Vec<Conflict>,
    #[serde(default)]
    pub customized_count: u32,
    #[serde(default)]
    pub recording_target: Option<RebindTarget>,
}

impl From<&CatalogSnapshot> for ShortcutUiState {
    fn from(snapshot: &CatalogSnapshot) -> Self {
        Self {
            groups: snapshot.groups.clone(),
            probe_sequence: snapshot.probe_sequence.clone(),
            probe_status: snapshot.probe_status.clone(),
            shortcut_count: snapshot.shortcut_count,
            collection_view: snapshot.collection_view,
            conflicts: snapshot.conflicts.clone(),
            customized_count: snapshot.customized_count,
            recording_target: snapshot.recording_target.clone(),
        }
    }
}

impl From<&ShortcutUiState> for CatalogSnapshot {
    fn from(state: &ShortcutUiState) -> Self {
        Self {
            groups: state.groups.clone(),
            probe_sequence: state.probe_sequence.clone(),
            probe_status: state.probe_status.clone(),
            shortcut_count: state.shortcut_count,
            collection_view: state.collection_view,
            conflicts: state.conflicts.clone(),
            customized_count: state.customized_count,
            recording_target: state.recording_target.clone(),
        }
    }
}

#[vmux_page::page(
    owner = crate::plugin::Feature,
    page = "shortcuts",
    component = ShortcutsPageView,
    states = [PageAddressUiState, ThemeUiState, ShortcutUiState]
)]
pub(crate) struct ShortcutsPage;

pub(crate) struct ShortcutPagePlugin;

impl Plugin for ShortcutPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ShortcutsPage::plugin(),
            HostedUiPlugin::<CatalogView>::new(ShortcutsPage::manifest()),
            ViewCaptureBridgePlugin,
            UiStateMapPlugin::<CatalogSnapshot, ShortcutUiState>::default(),
            MappedCommandPlugin::<OpenRequest, Feature> {
                ids: &["open_shortcuts"],
                map: |_| {
                    Some(OpenRequest {
                        url: Some(ShortcutsPage::url().to_string()),
                        policy: OpenPolicy::FocusReusable,
                    })
                },
                owner: PhantomData,
            },
            UiEventMessagePlugin::<ShortcutProbePressRequest, ProbePressRequest> {
                map: |target, payload| ProbePressRequest {
                    target,
                    stroke: payload.stroke.clone(),
                    pressed_at_ms: None,
                },
            },
            UiEventMessagePlugin::<ShortcutProbeClearRequest, ProbeClearRequest> {
                map: |target, _| ProbeClearRequest { target },
            },
            UiEventMessagePlugin::<ShortcutCollectionViewRequest, CollectionViewRequest> {
                map: |target, payload| CollectionViewRequest {
                    target,
                    view: payload.view,
                },
            },
            UiEventMessagePlugin::<ShortcutRebindTargetRequest, RebindTargetRequest> {
                map: |view, payload| RebindTargetRequest {
                    view,
                    target: payload.target.clone(),
                },
            },
            UiEventMessagePlugin::<RebindShortcutRequest, RebindRequest> {
                map: |target, payload| RebindRequest {
                    target: Some(target),
                    command_id: payload.command_id.clone(),
                    strokes: payload.strokes.clone(),
                    scope: payload.scope.clone(),
                },
            },
            UiEventMessagePlugin::<ClearShortcutRequest, ClearRequest> {
                map: |_, payload| ClearRequest {
                    command_id: payload.command_id.clone(),
                    scope: payload.scope.clone(),
                },
            },
            UiEventMessagePlugin::<ResetShortcutRequest, ResetRequest> {
                map: |_, payload| ResetRequest {
                    command_id: payload.command_id.clone(),
                    scope: payload.scope.clone(),
                },
            },
            UiEventMessagePlugin::<ResetAllShortcutsRequest, ResetAllRequest> {
                map: |_, _| ResetAllRequest,
            },
        ))
        .add_message::<OpenRequest>();
    }
}

#[component]
fn ShortcutsPageView() -> Element {
    let binding = use_ui_state::<ShortcutUiState>();
    let current = (binding.state)();
    let snapshot = CatalogSnapshot::from(&current);

    rsx! {
        Page {
            state: snapshot,
            on_probe_press: move |stroke: Stroke| {
                let _ = send(&ShortcutProbePressRequest { stroke });
            },
            on_probe_clear: move |()| {
                let _ = send(&ShortcutProbeClearRequest);
            },
            on_collection_view: move |view: CollectionView| {
                let _ = send(&ShortcutCollectionViewRequest { view });
            },
            on_rebind: move |(command_id, strokes, scope): (String, Vec<Stroke>, Option<String>)| {
                let _ = send(&RebindShortcutRequest {
                    command_id,
                    strokes,
                    scope,
                });
            },
            on_clear: move |(command_id, scope): (String, Option<String>)| {
                let _ = send(&ClearShortcutRequest { command_id, scope });
            },
            on_reset: move |(command_id, scope): (String, Option<String>)| {
                let _ = send(&ResetShortcutRequest { command_id, scope });
            },
            on_reset_all: move |()| {
                let _ = send(&ResetAllShortcutsRequest);
            },
            on_rebind_target: move |target: Option<RebindTarget>| {
                let _ = send(&ShortcutRebindTargetRequest { target });
            },
        }
    }
}
