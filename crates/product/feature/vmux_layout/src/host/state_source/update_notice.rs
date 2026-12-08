use bevy::prelude::*;
use vmux_ecs::UiStateWrite;

use crate::cef::LayoutCef;
use crate::event::{UpdateCleared, UpdateProgress, UpdateReady};
use crate::projection::LayoutUiProjectionSet;
use crate::state::LayoutUiState;
use crate::{UpdateStage, UpdateState};

use super::{FocusedLayout, LayoutDelivery};

pub(super) struct UpdateNoticePlugin;

impl Plugin for UpdateNoticePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(retire)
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

struct UpdateNoticeReceiptOps<'a>(&'a UpdateNoticeReceipt);

impl UpdateNoticeReceiptOps<'_> {
    fn matches(&self, state: &UpdateState) -> bool {
        self.0.stage == state.stage
            && self.0.version == state.version
            && self.0.downloaded == state.downloaded
            && self.0.total == state.total
    }
}

fn retire(removed: On<Remove<LayoutCef>>, mut commands: Commands) {
    commands
        .entity(removed.event_target())
        .try_remove::<UpdateNoticeReceipt>();
}

fn push(
    mut commands: Commands,
    delivery: LayoutDelivery,
    layout: FocusedLayout,
    state: Option<Single<&UpdateState>>,
    receipts: Query<&UpdateNoticeReceipt, With<LayoutCef>>,
) {
    let Some(state) = state else {
        return;
    };
    let Some((cef_e, page_ready_changed)) = layout.get() else {
        return;
    };
    if !delivery.available(cef_e) {
        return;
    }
    let unchanged = receipts
        .get(cef_e)
        .is_ok_and(|previous| UpdateNoticeReceiptOps(previous).matches(&state));
    if unchanged && (!page_ready_changed || crate::UpdateStateOps(&state).is_idle()) {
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
