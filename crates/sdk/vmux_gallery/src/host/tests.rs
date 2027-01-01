use vmux_ecs::{PageHydration, PageHydrationState, PageMetadata};

use super::*;
use crate::{ArgsPatch, Examples, Snapshot, StoryDefinition};

#[test]
fn registered_ron_definitions_decode_and_accept_every_named_preset() {
    let mut app = App::new();
    app.add_plugins(GalleryPlugin);
    for story in Story::ALL {
        let page = app
            .world_mut()
            .spawn((
                PageMetadata {
                    url: String::from(story),
                    ..Default::default()
                },
                Preview::default(),
            ))
            .id();
        let preview = app.world().get::<Preview>(page).unwrap();
        let definition = StoryDefinition::from(preview.story);
        assert!(
            <()>::try_from(&definition.defaults).is_ok(),
            "{}",
            definition.title
        );
        for (index, preset) in definition.presets.iter().enumerate() {
            let revision = app.world().get::<Preview>(page).unwrap().revision;
            app.world_mut().write_message(PresetRequest {
                target: page,
                revision,
                index,
            });
            app.update();
            let preview = app.world().get::<Preview>(page).unwrap();
            assert_eq!(
                preview.revision,
                revision + 1,
                "rejected RON preset: {} / {}",
                definition.title,
                preset.name,
            );
        }
        app.world_mut().despawn(page);
    }
}

#[test]
fn colocated_ron_presets_apply_typed_conditions_and_reset_prior_args() {
    let mut app = App::new();
    app.add_plugins(GalleryPlugin);
    let page = app.world_mut().spawn(Preview::default()).id();
    app.world_mut().write_message(ConfigureRequest {
        target: page,
        revision: 0,
        args: ArgsPatch {
            text: Some("Prior content".into()),
            ..Default::default()
        },
    });
    let definition = StoryDefinition::from(app.world().get::<Preview>(page).unwrap().story);
    let index = definition
        .presets
        .iter()
        .position(|preset| preset.name == "DisabledOutline")
        .expect("required Button preset");
    app.world_mut().write_message(PresetRequest {
        target: page,
        revision: 0,
        index,
    });
    app.update();
    let preview = app.world().get::<Preview>(page).unwrap();
    assert!(preview.disabled);
    assert_eq!(preview.text, "Disabled preview");
    assert_eq!(preview.button_variant, "outline");
    assert_eq!(preview.button_size, "md");
    app.world_mut().write_message(PresetRequest {
        target: page,
        revision: 1,
        index: 0,
    });
    app.update();
    let preview = app.world().get::<Preview>(page).unwrap();
    assert!(!preview.disabled);
    assert!(preview.text.is_empty());
}

#[test]
fn controls_change_multiple_conditions_while_the_preview_is_disabled() {
    let mut app = App::new();
    app.add_plugins(GalleryPlugin);
    let page = app.world_mut().spawn(Preview::default()).id();
    app.world_mut().write_message(ConfigureRequest {
        target: page,
        revision: 0,
        args: ArgsPatch {
            disabled: Some(true),
            text: Some("Disabled preview".into()),
            model: Some("fast".into()),
            has_attachment: Some(true),
            ..Default::default()
        },
    });
    app.update();
    let preview = app.world().get::<Preview>(page).unwrap();
    assert!(preview.disabled && preview.has_attachment);
    assert_eq!(preview.text, "Disabled preview");
    assert_eq!(preview.model, "fast");
    app.world_mut().write_message(TextRequest {
        target: page,
        revision: 0,
        text: "interactive input".into(),
    });
    app.update();
    assert_eq!(
        app.world().get::<Preview>(page).unwrap().text,
        "Disabled preview"
    );
    app.world_mut().write_message(ConfigureRequest {
        target: page,
        revision: 0,
        args: ArgsPatch {
            text: Some("should not apply".into()),
            model: Some("unknown".into()),
            ..Default::default()
        },
    });
    app.update();
    assert_eq!(
        app.world().get::<Preview>(page).unwrap().text,
        "Disabled preview"
    );
    app.world_mut().write_message(ConfigureRequest {
        target: page,
        revision: 0,
        args: ArgsPatch {
            text: Some("Controls still work".into()),
            ..Default::default()
        },
    });
    app.update();
    assert_eq!(
        app.world().get::<Preview>(page).unwrap().text,
        "Controls still work"
    );
}

#[test]
fn component_routes_drive_selection_and_discard_stale_preview_callbacks() {
    let mut app = App::new();
    app.add_plugins(GalleryPlugin);
    let page = app
        .world_mut()
        .spawn(PageMetadata {
            url: format!("app://ui/{}", String::from(Story::Input)),
            title: "Input".into(),
            ..Default::default()
        })
        .id();
    app.world_mut().entity_mut(page).insert(Preview::default());
    app.world_mut().write_message(TextRequest {
        target: page,
        revision: 1,
        text: "hello".into(),
    });
    app.update();
    assert_eq!(app.world().get::<Preview>(page).unwrap().text, "hello");
    app.world_mut().get_mut::<PageMetadata>(page).unwrap().url =
        format!("app://ui/{}", String::from(Story::PromptComposer));
    app.update();
    let preview = app.world().get::<Preview>(page).unwrap();
    assert_eq!(preview.story, Story::PromptComposer);
    assert!(preview.text.is_empty());
    app.world_mut().write_message(TextRequest {
        target: page,
        revision: 1,
        text: "stale".into(),
    });
    app.update();
    assert!(app.world().get::<Preview>(page).unwrap().text.is_empty());
    let snapshot = app.world().get::<Snapshot>(page).unwrap();
    assert_eq!(snapshot.story, Story::PromptComposer);
    assert_eq!(snapshot.url, "app://ui/composer");
    app.world_mut().get_mut::<PageMetadata>(page).unwrap().url =
        format!("app://ui/{}", String::from(Story::Input));
    app.update();
    assert_eq!(
        app.world().get::<Preview>(page).unwrap().story,
        Story::Input
    );
}

#[test]
fn composer_submit_attachment_and_stop_remain_isolated_preview_operations() {
    let mut app = App::new();
    app.add_plugins(GalleryPlugin);
    let first = app.world_mut().spawn(Preview::default()).id();
    let second = app.world_mut().spawn(Preview::default()).id();
    app.world_mut().write_message(TextRequest {
        target: first,
        revision: 0,
        text: "Explain this component".into(),
    });
    app.world_mut().write_message(AttachRequest {
        target: first,
        revision: 0,
    });
    app.world_mut().write_message(SubmitRequest {
        target: first,
        revision: 0,
    });
    app.update();
    let preview = app.world().get::<Preview>(first).unwrap();
    assert!(preview.running);
    assert_eq!(preview.submitted, "Explain this component");
    assert!(preview.text.is_empty());
    assert_eq!(Examples::from(preview).attachments.len(), 1);
    assert!(!app.world().get::<Preview>(second).unwrap().running);
    app.world_mut().write_message(StopRequest {
        target: first,
        revision: 0,
    });
    app.world_mut().write_message(RemoveAttachmentRequest {
        target: first,
        revision: 0,
        index: 0,
    });
    app.update();
    let preview = app.world().get::<Preview>(first).unwrap();
    assert!(!preview.running);
    assert!(Examples::from(preview).attachments.is_empty());
}

#[test]
fn disabled_controls_refuse_preview_input_and_reset_restores_controls() {
    let mut app = App::new();
    app.add_plugins(GalleryPlugin);
    let page = app.world_mut().spawn(Preview::default()).id();
    app.world_mut().write_message(DisabledRequest {
        target: page,
        disabled: true,
    });
    app.world_mut().write_message(AttachRequest {
        target: page,
        revision: 0,
    });
    app.world_mut().write_message(TextRequest {
        target: page,
        revision: 0,
        text: "ignored".into(),
    });
    app.update();
    assert!(!app.world().get::<Preview>(page).unwrap().has_attachment);
    assert_eq!(
        app.world().get::<Preview>(page).unwrap().interaction_count,
        0
    );
    app.world_mut().write_message(ResetRequest { target: page });
    app.update();
    app.world_mut().write_message(TextRequest {
        target: page,
        revision: 1,
        text: "accepted".into(),
    });
    app.update();
    assert_eq!(app.world().get::<Preview>(page).unwrap().text, "accepted");
}

#[test]
fn progress_refuses_non_finite_values_and_clamps_finite_input() {
    let mut app = App::new();
    app.add_plugins(GalleryPlugin);
    let page = app.world_mut().spawn(Preview::default()).id();
    for (value, expected) in [
        (150.0, 100.0),
        (f64::NAN, 100.0),
        (f64::INFINITY, 100.0),
        (-10.0, 0.0),
    ] {
        app.world_mut().write_message(ProgressRequest {
            target: page,
            revision: 0,
            value,
        });
        app.update();
        assert_eq!(app.world().get::<Preview>(page).unwrap().progress, expected);
    }
    assert_eq!(
        app.world().get::<Preview>(page).unwrap().interaction_count,
        2
    );
}

#[test]
fn component_urls_parse_root_queries_and_reject_foreign_or_unknown_paths() {
    for (url, expected) in [
        ("app://ui", Some(Story::Button)),
        ("app://ui/composer?state=send", Some(Story::PromptComposer)),
        ("app://ui/agent-menu/#selection", Some(Story::AgentMenu)),
        ("composer", Some(Story::PromptComposer)),
        ("app://ui.other/composer", None),
        ("https://ui/composer", None),
        ("app://ui/unknown", None),
    ] {
        assert_eq!(Story::try_from(url).ok(), expected, "{url}");
    }
}

#[test]
fn dormant_startup_skips_preview_until_first_gallery_page_open() {
    let mut app = App::new();
    app.add_plugins(GalleryPlugin);
    let hydration = app
        .world_mut()
        .spawn(PageHydration::<GalleryPlugin>::default())
        .id();
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(
        app.world()
            .get::<PageHydration<GalleryPlugin>>(hydration)
            .unwrap()
            .state,
        PageHydrationState::Dormant
    );
    assert_eq!(
        app.world_mut()
            .query::<&Preview>()
            .iter(app.world())
            .count(),
        0
    );

    let page = app
        .world_mut()
        .spawn((
            PageMetadata {
                url: "app://ui/button".into(),
                title: "Gallery".into(),
                ..Default::default()
            },
            Preview::default(),
        ))
        .id();
    app.update();

    assert_eq!(
        app.world()
            .get::<PageHydration<GalleryPlugin>>(hydration)
            .unwrap()
            .state,
        PageHydrationState::Active
    );
    assert_eq!(
        app.world().get::<Snapshot>(page).unwrap().story,
        Story::Button
    );
}
