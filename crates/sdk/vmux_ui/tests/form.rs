use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ecs::Dirty;
use vmux_ui::widgets::{
    FormBlurFieldRequest, FormChangeFieldRequest, FormCompleteSubmitRequest, FormFieldEntry,
    FormFieldTouched, FormKey, FormPlugin, FormRegisterFieldRequest, FormResetRequest,
    FormSetErrorRequest, FormState, FormStatus, FormSubmitRequest, FormSubmitted,
    FormValidateRequest,
};

#[test]
fn form_plugin_tracks_dirty_touched_validation_submit_and_reset() {
    let mut app = App::new();
    app.add_plugins(FormPlugin);

    app.world_mut().write_message(FormRegisterFieldRequest {
        form_id: "project".into(),
        name: "title".into(),
        initial_value: String::new(),
        required: true,
        min_len: Some(3),
        max_len: Some(12),
    });
    app.update();

    app.world_mut().write_message(FormSubmitRequest {
        form_id: "project".into(),
    });
    app.update();

    let state = app
        .world_mut()
        .query::<(&FormKey, &FormState)>()
        .iter(app.world())
        .find(|(k, _)| k.id == "project")
        .unwrap()
        .1;
    assert_eq!(state.status, FormStatus::Invalid);
    assert!(!state.valid);
    assert_eq!(state.submit_count, 1);

    let (field, is_touched) = app
        .world_mut()
        .query::<(&FormFieldEntry, Has<FormFieldTouched>)>()
        .single(app.world())
        .unwrap();
    assert_eq!(field.error.as_deref(), Some("required"));
    assert!(is_touched);

    app.world_mut().write_message(FormChangeFieldRequest {
        form_id: "project".into(),
        name: "title".into(),
        value: "ab".into(),
    });
    app.world_mut().write_message(FormValidateRequest {
        form_id: "project".into(),
    });
    app.update();
    let (field, is_dirty) = app
        .world_mut()
        .query::<(&FormFieldEntry, Has<Dirty<FormFieldEntry>>)>()
        .single(app.world())
        .unwrap();
    assert!(is_dirty);
    assert_eq!(field.error.as_deref(), Some("min_len:3"));

    app.world_mut().write_message(FormChangeFieldRequest {
        form_id: "project".into(),
        name: "title".into(),
        value: "vmux".into(),
    });
    app.world_mut().write_message(FormSubmitRequest {
        form_id: "project".into(),
    });
    app.update();

    let mut cursor = app
        .world()
        .resource::<Messages<FormSubmitted>>()
        .get_cursor();
    let emitted: Vec<_> = cursor
        .read(app.world().resource::<Messages<FormSubmitted>>())
        .collect();
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].values, vec![("title".into(), "vmux".into())]);

    app.world_mut().write_message(FormCompleteSubmitRequest {
        form_id: "project".into(),
        succeeded: true,
    });
    app.update();
    let completed_state = app
        .world_mut()
        .query::<(&FormKey, &FormState)>()
        .single(app.world())
        .unwrap()
        .1;
    assert_eq!(completed_state.status, FormStatus::Submitted);

    app.world_mut().write_message(FormSetErrorRequest {
        form_id: "project".into(),
        name: "title".into(),
        error: Some("taken".into()),
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&FormFieldEntry>()
            .single(app.world())
            .unwrap()
            .error
            .as_deref(),
        Some("taken")
    );

    app.world_mut().write_message(FormResetRequest {
        form_id: "project".into(),
    });
    app.update();
    let (reset_field, dirty_after, touched_after) = app
        .world_mut()
        .query::<(
            &FormFieldEntry,
            Has<Dirty<FormFieldEntry>>,
            Has<FormFieldTouched>,
        )>()
        .single(app.world())
        .unwrap();
    assert_eq!(reset_field.value, "");
    assert!(reset_field.error.is_none());
    assert!(!dirty_after);
    assert!(!touched_after);

    app.world_mut().write_message(FormBlurFieldRequest {
        form_id: "project".into(),
        name: "title".into(),
    });
    app.update();
    let touched_again = app
        .world_mut()
        .query_filtered::<Has<FormFieldTouched>, With<FormFieldEntry>>()
        .single(app.world())
        .unwrap();
    assert!(touched_again);
}
