use bevy::prelude::*;
use bevy_cef::prelude::Browsers;
use vmux_ecs::ui::UiIpcReady;
use vmux_ecs::{CascadeRemovePlugin, UiStateWrite, UpdateStage, UpdateState};

use crate::cef::LayoutCef;
use crate::event::{UpdateCleared, UpdateProgress, UpdateReady};
use crate::projection::LayoutUiProjectionSet;
use crate::state::LayoutUiState;

use super::FocusedLayout;

pub(super) struct UpdateNoticePlugin;

impl Plugin for UpdateNoticePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CascadeRemovePlugin::<LayoutCef, UpdateNoticeReceipt>::default())
            .add_systems(PostUpdate, push.in_set(LayoutUiProjectionSet::Source));
    }
}

#[derive(Component)]
pub struct UpdateNoticeReceipt {
    stage: UpdateStage,
    version: String,
    downloaded: u64,
    total: u64,
}

impl UpdateNoticeReceipt {
    fn from_state(state: &UpdateState) -> Self {
        Self {
            stage: state.stage,
            version: state.version.clone(),
            downloaded: state.downloaded,
            total: state.total,
        }
    }
}

fn push(
    mut commands: Commands,
    browsers: Option<NonSend<Browsers>>,
    layout: FocusedLayout,
    state: Option<Single<&UpdateState>>,
    receipts: Query<(Has<UiIpcReady>, Option<&UpdateNoticeReceipt>), With<LayoutCef>>,
) {
    let Some(state) = state else {
        return;
    };
    let Some((cef_e, page_ready_changed)) = layout.get() else {
        return;
    };
    let Ok((surface_ready, previous)) = receipts.get(cef_e) else {
        return;
    };
    let delivery_ready = surface_ready
        || browsers
            .as_ref()
            .is_some_and(|browsers| browsers.can_emit_to(&cef_e));
    if !delivery_ready {
        return;
    }
    let unchanged = previous.is_some_and(|previous| {
        previous.stage == state.stage
            && previous.version == state.version
            && previous.downloaded == state.downloaded
            && previous.total == state.total
    });
    if unchanged && (!page_ready_changed || state.stage == UpdateStage::Idle) {
        return;
    }
    match state.stage {
        UpdateStage::Idle => {
            commands.trigger(UiStateWrite::<LayoutUiState>::from_event(
                cef_e,
                &UpdateCleared,
            ));
        }
        UpdateStage::Downloading => {
            commands.trigger(UiStateWrite::<LayoutUiState>::from_event(
                cef_e,
                &UpdateProgress {
                    version: state.version.clone(),
                    downloaded: state.downloaded,
                    total: state.total,
                    installing: false,
                },
            ));
        }
        UpdateStage::Installing => {
            commands.trigger(UiStateWrite::<LayoutUiState>::from_event(
                cef_e,
                &UpdateProgress {
                    version: state.version.clone(),
                    downloaded: 0,
                    total: 0,
                    installing: true,
                },
            ));
        }
        UpdateStage::Ready => {
            commands.trigger(UiStateWrite::<LayoutUiState>::from_event(
                cef_e,
                &UpdateReady {
                    version: state.version.clone(),
                },
            ));
        }
    }
    commands
        .entity(cef_e)
        .insert(UpdateNoticeReceipt::from_state(&state));
}
