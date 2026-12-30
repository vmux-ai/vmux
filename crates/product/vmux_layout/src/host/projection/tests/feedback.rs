use bevy_app::prelude::*;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use vmux_api::UiStateProjection;
use vmux_ecs::feedback::{
    ConfirmPromptResolved, OpenConfirmPrompt, PushToast, ToastActionTriggered, ToastSeverity,
};

use crate::cef::LayoutCef;
use crate::event::{
    DismissToastUiRequest, FeedbackToastSeverity, ResolveConfirmPromptUiRequest,
    TriggerToastActionUiRequest,
};
use crate::state::LayoutUiState;

use super::super::LayoutUiProjectionPlugin;

#[derive(Resource, Default)]
struct ProjectedLayoutState(LayoutUiState);

fn capture(
    update: On<vmux_ecs::UiStateWrite<LayoutUiState>>,
    mut state: ResMut<ProjectedLayoutState>,
) {
    state.0.apply(update.update.clone());
}

fn feedback_app() -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutUiProjectionPlugin,
    ))
    .init_resource::<ProjectedLayoutState>()
    .add_observer(capture);
    let layout = app.world_mut().spawn(LayoutCef).id();
    app.update();
    (app, layout)
}

#[test]
fn push_toast_projects_to_ui_state_and_action_ui_request_triggers_host_message() {
    let (mut app, layout) = feedback_app();

    app.world_mut().write_message(PushToast {
        severity: ToastSeverity::Warning,
        title: "Tab closed".into(),
        detail: Some("Workspace tab archived".into()),
        undo_token: Some("undo:tab:42".into()),
        action_label: Some("Undo".into()),
        auto_dismiss_ms: Some(0),
    });
    app.update();

    let feedback = &app.world().resource::<ProjectedLayoutState>().0.feedback;
    assert_eq!(feedback.toasts.len(), 1);
    let toast = &feedback.toasts[0];
    assert_eq!(toast.severity, FeedbackToastSeverity::Warning);
    assert_eq!(toast.title, "Tab closed");
    assert_eq!(toast.detail.as_deref(), Some("Workspace tab archived"));
    assert_eq!(toast.action_label.as_deref(), Some("Undo"));
    let toast_id = toast.id;

    app.world_mut()
        .trigger(vmux_ecs::UiEvent::<TriggerToastActionUiRequest> {
            page: layout,
            payload: TriggerToastActionUiRequest { id: toast_id },
        });
    app.update();

    let triggered: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<ToastActionTriggered>>()
        .drain()
        .collect();
    assert_eq!(triggered.len(), 1);
    assert_eq!(triggered[0].id, toast_id);
    assert_eq!(triggered[0].undo_token.as_deref(), Some("undo:tab:42"));
    assert_eq!(triggered[0].action_label.as_deref(), Some("Undo"));
    assert!(
        app.world()
            .resource::<ProjectedLayoutState>()
            .0
            .feedback
            .toasts
            .is_empty()
    );
}

#[test]
fn dismiss_toast_ui_request_removes_toast_from_projected_ui_state() {
    let (mut app, layout) = feedback_app();

    app.world_mut().write_message(PushToast {
        severity: ToastSeverity::Info,
        title: "Build ready".into(),
        auto_dismiss_ms: Some(0),
        ..Default::default()
    });
    app.update();

    let toast_id = app
        .world()
        .resource::<ProjectedLayoutState>()
        .0
        .feedback
        .toasts[0]
        .id;

    app.world_mut()
        .trigger(vmux_ecs::UiEvent::<DismissToastUiRequest> {
            page: layout,
            payload: DismissToastUiRequest { id: toast_id },
        });
    app.update();

    assert!(
        app.world()
            .resource::<ProjectedLayoutState>()
            .0
            .feedback
            .toasts
            .is_empty()
    );
}

#[test]
fn open_confirm_prompt_projects_to_ui_state_and_resolve_ui_request_emits_resolution() {
    let (mut app, layout) = feedback_app();

    app.world_mut().write_message(OpenConfirmPrompt {
        title: "Delete workspace".into(),
        body: "Removes local metadata.".into(),
        confirm_label: "Delete".into(),
        cancel_label: "Cancel".into(),
        destructive: true,
        correlation_key: "workspace:alpha".into(),
    });
    app.world_mut().write_message(OpenConfirmPrompt {
        title: "Clear cache".into(),
        body: "Purges cached artifacts.".into(),
        confirm_label: "Clear".into(),
        cancel_label: "Keep".into(),
        destructive: false,
        correlation_key: "cache:beta".into(),
    });
    app.update();

    let first_id = {
        let confirm = app
            .world()
            .resource::<ProjectedLayoutState>()
            .0
            .feedback
            .confirm
            .as_ref()
            .expect("first confirm prompt projected");
        assert_eq!(confirm.title, "Delete workspace");
        assert_eq!(confirm.body, "Removes local metadata.");
        assert_eq!(confirm.confirm_label, "Delete");
        assert_eq!(confirm.cancel_label, "Cancel");
        assert!(confirm.destructive);
        confirm.id
    };

    app.world_mut()
        .trigger(vmux_ecs::UiEvent::<ResolveConfirmPromptUiRequest> {
            page: layout,
            payload: ResolveConfirmPromptUiRequest {
                id: first_id,
                confirmed: true,
            },
        });
    app.update();

    let resolved: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<ConfirmPromptResolved>>()
        .drain()
        .collect();
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].id, first_id);
    assert_eq!(resolved[0].correlation_key, "workspace:alpha");
    assert!(resolved[0].confirmed);

    let second_id = {
        let confirm = app
            .world()
            .resource::<ProjectedLayoutState>()
            .0
            .feedback
            .confirm
            .as_ref()
            .expect("queued confirm prompt promoted");
        assert_eq!(confirm.title, "Clear cache");
        assert!(!confirm.destructive);
        confirm.id
    };

    app.world_mut()
        .trigger(vmux_ecs::UiEvent::<ResolveConfirmPromptUiRequest> {
            page: layout,
            payload: ResolveConfirmPromptUiRequest {
                id: second_id,
                confirmed: false,
            },
        });
    app.update();

    let resolved: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<ConfirmPromptResolved>>()
        .drain()
        .collect();
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].id, second_id);
    assert_eq!(resolved[0].correlation_key, "cache:beta");
    assert!(!resolved[0].confirmed);
    assert!(
        app.world()
            .resource::<ProjectedLayoutState>()
            .0
            .feedback
            .confirm
            .is_none()
    );
}
