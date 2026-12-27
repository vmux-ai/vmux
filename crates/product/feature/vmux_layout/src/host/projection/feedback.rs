use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::feedback::{
    ConfirmPromptState, DismissToast, FeedbackPlugin, ResolveConfirmPrompt, ToastQueue,
    TriggerToastAction,
};

use crate::cef::LayoutCef;
use crate::event::{
    DismissToastUiRequest, FeedbackConfirmPrompt, FeedbackToastRow, FeedbackUiState,
    ResolveConfirmPromptUiRequest, TriggerToastActionUiRequest,
};
use crate::state::LayoutUiState;

use super::LayoutUiProjectionSet;

pub(super) struct FeedbackProjectionPlugin;

impl Plugin for FeedbackProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeedbackPlugin,
            vmux_ecs::UiIpcEventPlugin::<(
                DismissToastUiRequest,
                TriggerToastActionUiRequest,
                ResolveConfirmPromptUiRequest,
            )>::default(),
        ))
        .add_observer(dismiss_toast)
        .add_observer(trigger_toast_action)
        .add_observer(resolve_confirm_prompt)
        .add_systems(PostUpdate, project.in_set(LayoutUiProjectionSet::Derive))
        .add_systems(PostUpdate, publish.in_set(LayoutUiProjectionSet::Publish));
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FeedbackProjection(pub(super) FeedbackUiState);

fn project(
    queues: Populated<Ref<ToastQueue>>,
    confirms: Populated<Ref<ConfirmPromptState>>,
    layouts: Populated<(Entity, Option<&FeedbackProjection>), With<LayoutCef>>,
    mut commands: Commands,
) {
    let Some(queue) = queues.iter().next() else {
        return;
    };
    let Some(confirm) = confirms.iter().next() else {
        return;
    };
    let any_uninitialized = layouts.iter().any(|(_, previous)| previous.is_none());
    if !queue.is_changed() && !confirm.is_changed() && !any_uninitialized {
        return;
    }
    let next = FeedbackUiState {
        toasts: queue.entries.iter().map(FeedbackToastRow::from).collect(),
        confirm: confirm.active.as_ref().map(FeedbackConfirmPrompt::from),
    };
    for (entity, previous) in &layouts {
        if previous.is_some_and(|previous| previous.0 == next) {
            continue;
        }
        commands
            .entity(entity)
            .insert(FeedbackProjection(next.clone()));
    }
}

fn publish(
    projections: Populated<(Entity, &FeedbackProjection), Changed<FeedbackProjection>>,
    mut commands: Commands,
) {
    for (entity, projection) in &projections {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity,
            &projection.0,
        ));
    }
}

fn dismiss_toast(
    trigger: On<vmux_ecs::UiEvent<DismissToastUiRequest>>,
    mut requests: MessageWriter<DismissToast>,
) {
    requests.write(DismissToast {
        id: trigger.event().payload.id,
    });
}

fn trigger_toast_action(
    trigger: On<vmux_ecs::UiEvent<TriggerToastActionUiRequest>>,
    mut requests: MessageWriter<TriggerToastAction>,
) {
    requests.write(TriggerToastAction {
        id: trigger.event().payload.id,
    });
}

fn resolve_confirm_prompt(
    trigger: On<vmux_ecs::UiEvent<ResolveConfirmPromptUiRequest>>,
    mut requests: MessageWriter<ResolveConfirmPrompt>,
) {
    let payload = trigger.event().payload;
    requests.write(ResolveConfirmPrompt {
        id: payload.id,
        confirmed: payload.confirmed,
    });
}
