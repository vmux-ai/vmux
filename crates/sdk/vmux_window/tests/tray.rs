#![cfg(feature = "tray")]

use std::thread;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::channel::MessageSender;
use vmux_window::tray::{
    CreateTrayRequest, IconImage, InjectTrayIconClick, InjectTrayMenuClick, RemoveTrayRequest,
    SetIconImageRequest, TrayBackend, TrayIcon, TrayIconClicked, TrayId, TrayMenuItemClicked,
    TrayMenuItemId, TrayMenuItemKind, TrayPlugin, TrayRecordedAction, TrayRecordedActions, TraySet,
    UpdateTrayRequest,
};

#[derive(Resource, Default)]
struct ObservedMenuClicks(Vec<TrayMenuItemClicked>);

#[derive(Resource, Default)]
struct ReadMenuClicks(Vec<TrayMenuItemClicked>);

#[derive(Resource, Default)]
struct ObservedIconClicks(Vec<TrayIconClicked>);

#[derive(Resource, Default)]
struct ReadIconClicks(Vec<TrayIconClicked>);

fn test_app() -> App {
    let mut app = App::new();
    app.add_plugins(TrayPlugin)
        .insert_resource(TrayBackend::Headless)
        .init_resource::<ObservedMenuClicks>()
        .init_resource::<ReadMenuClicks>()
        .init_resource::<ObservedIconClicks>()
        .init_resource::<ReadIconClicks>()
        .add_observer(
            |trigger: On<TrayMenuItemClicked>, mut log: ResMut<ObservedMenuClicks>| {
                log.0.push(trigger.event().clone());
            },
        )
        .add_observer(
            |trigger: On<TrayIconClicked>, mut log: ResMut<ObservedIconClicks>| {
                log.0.push(trigger.event().clone());
            },
        )
        .add_systems(
            Update,
            (
                |mut reader: MessageReader<TrayMenuItemClicked>,
                 mut log: ResMut<ReadMenuClicks>| {
                    for event in reader.read() {
                        log.0.push(event.clone());
                    }
                },
                |mut reader: MessageReader<TrayIconClicked>, mut log: ResMut<ReadIconClicks>| {
                    for event in reader.read() {
                        log.0.push(event.clone());
                    }
                },
            )
                .after(TraySet::Dispatch),
        );
    app
}

fn trays(app: &mut App) -> Vec<TrayIcon> {
    let mut query = app.world_mut().query::<&TrayIcon>();
    query.iter(app.world()).cloned().collect()
}

fn recorded_actions(app: &mut App) -> Vec<TrayRecordedAction> {
    let world = app.world_mut();
    world
        .query::<&TrayRecordedActions>()
        .single(world)
        .expect("tray recorded actions entity")
        .actions
        .clone()
}

fn sample_menu() -> Vec<TrayMenuItemKind> {
    vec![
        TrayMenuItemKind::Action {
            id: TrayMenuItemId("open".to_string()),
            label: "Open Window".to_string(),
            enabled: true,
        },
        TrayMenuItemKind::Checkbox {
            id: TrayMenuItemId("autostart".to_string()),
            label: "Launch at Login".to_string(),
            checked: false,
            enabled: true,
        },
        TrayMenuItemKind::Action {
            id: TrayMenuItemId("disabled_action".to_string()),
            label: "Unavailable".to_string(),
            enabled: false,
        },
        TrayMenuItemKind::Separator,
        TrayMenuItemKind::Submenu {
            label: "More".to_string(),
            items: Box::from([
                TrayMenuItemKind::Action {
                    id: TrayMenuItemId("nested_action".to_string()),
                    label: "Diagnostics".to_string(),
                    enabled: true,
                },
                TrayMenuItemKind::Checkbox {
                    id: TrayMenuItemId("nested_disabled".to_string()),
                    label: "Locked".to_string(),
                    checked: true,
                    enabled: false,
                },
            ]),
        },
    ]
}

#[test]
fn create_tray_spawns_canonical_entity_and_records_action() {
    let mut app = test_app();
    let menu = sample_menu();

    app.world_mut().write_message(CreateTrayRequest {
        id: TrayId("main".to_string()),
        tooltip: "Vmux".to_string(),
        title: Some("Vmux".to_string()),
        icon_name: Some("terminal".to_string()),
        menu: menu.clone(),
    });
    app.world_mut().write_message(CreateTrayRequest {
        id: TrayId("   ".to_string()),
        tooltip: "Ignored".to_string(),
        title: None,
        icon_name: None,
        menu: Vec::new(),
    });

    app.update();

    let all = trays(&mut app);
    assert_eq!(all.len(), 1);
    assert_eq!(
        all[0],
        TrayIcon {
            id: TrayId("main".to_string()),
            tooltip: "Vmux".to_string(),
            title: Some("Vmux".to_string()),
            icon_name: Some("terminal".to_string()),
            visible: true,
            menu: menu.clone(),
        }
    );
    assert_eq!(
        recorded_actions(&mut app),
        vec![TrayRecordedAction::Create {
            id: TrayId("main".to_string()),
            tooltip: "Vmux".to_string(),
            title: Some("Vmux".to_string()),
            icon_name: Some("terminal".to_string()),
            visible: true,
            menu,
        }]
    );
}

#[test]
fn update_tray_applies_partial_updates_to_tooltip_title_visibility_and_menu() {
    let mut app = test_app();

    app.world_mut().write_message(CreateTrayRequest {
        id: TrayId("status".to_string()),
        tooltip: "Initial".to_string(),
        title: Some("Idle".to_string()),
        icon_name: Some("circle".to_string()),
        menu: sample_menu(),
    });
    app.update();

    let next_menu = vec![TrayMenuItemKind::Action {
        id: TrayMenuItemId("quit".to_string()),
        label: "Quit".to_string(),
        enabled: true,
    }];
    app.world_mut().write_message(UpdateTrayRequest {
        id: TrayId("status".to_string()),
        tooltip: Some("Running".to_string()),
        title: Some(None),
        visible: Some(false),
        menu: Some(next_menu.clone()),
    });
    app.update();

    let all = trays(&mut app);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].tooltip, "Running");
    assert_eq!(all[0].title, None);
    assert_eq!(all[0].icon_name.as_deref(), Some("circle"));
    assert!(!all[0].visible);
    assert_eq!(all[0].menu, next_menu);

    let actions = recorded_actions(&mut app);
    assert_eq!(actions.len(), 2);
    assert!(matches!(actions[0], TrayRecordedAction::Create { .. }));
    assert!(matches!(
        &actions[1],
        TrayRecordedAction::Update {
            id,
            tooltip,
            title,
            visible,
            ..
        } if id == &TrayId("status".to_string())
            && tooltip == "Running"
            && title.is_none()
            && !visible
    ));
}

#[test]
fn duplicate_id_create_upserts_existing_entity_across_and_within_frames() {
    let mut app = test_app();

    app.world_mut().write_message(CreateTrayRequest {
        id: TrayId("dup".to_string()),
        tooltip: "First".to_string(),
        title: Some("A".to_string()),
        icon_name: None,
        menu: Vec::new(),
    });
    app.world_mut().write_message(CreateTrayRequest {
        id: TrayId("dup".to_string()),
        tooltip: "Second".to_string(),
        title: Some("B".to_string()),
        icon_name: Some("bolt".to_string()),
        menu: Vec::new(),
    });
    app.update();

    let after_same_frame = trays(&mut app);
    assert_eq!(after_same_frame.len(), 1);
    assert_eq!(after_same_frame[0].tooltip, "Second");
    assert_eq!(after_same_frame[0].title.as_deref(), Some("B"));
    assert_eq!(after_same_frame[0].icon_name.as_deref(), Some("bolt"));

    app.world_mut().write_message(CreateTrayRequest {
        id: TrayId("dup".to_string()),
        tooltip: "Third".to_string(),
        title: None,
        icon_name: Some("star".to_string()),
        menu: sample_menu(),
    });
    app.update();

    let after_next_frame = trays(&mut app);
    assert_eq!(after_next_frame.len(), 1);
    assert_eq!(after_next_frame[0].tooltip, "Third");
    assert_eq!(after_next_frame[0].title, None);
    assert_eq!(after_next_frame[0].icon_name.as_deref(), Some("star"));
    assert_eq!(after_next_frame[0].menu.len(), 5);

    let actions = recorded_actions(&mut app);
    assert_eq!(actions.len(), 3);
    assert!(matches!(actions[0], TrayRecordedAction::Create { .. }));
    assert!(matches!(actions[1], TrayRecordedAction::Update { .. }));
    assert!(matches!(actions[2], TrayRecordedAction::Update { .. }));
}

#[test]
fn inject_menu_click_emits_message_and_observer_event_and_toggles_checkboxes() {
    let mut app = test_app();

    app.world_mut().write_message(CreateTrayRequest {
        id: TrayId("main".to_string()),
        tooltip: "Vmux".to_string(),
        title: None,
        icon_name: None,
        menu: sample_menu(),
    });
    app.update();

    app.world_mut().write_message(InjectTrayMenuClick {
        tray_id: TrayId("main".to_string()),
        item_id: TrayMenuItemId("open".to_string()),
    });
    app.world_mut().write_message(InjectTrayMenuClick {
        tray_id: TrayId("main".to_string()),
        item_id: TrayMenuItemId("autostart".to_string()),
    });
    app.world_mut().write_message(InjectTrayMenuClick {
        tray_id: TrayId("main".to_string()),
        item_id: TrayMenuItemId("nested_action".to_string()),
    });
    app.update();

    let expected = vec![
        TrayMenuItemClicked {
            tray_id: TrayId("main".to_string()),
            item_id: TrayMenuItemId("open".to_string()),
        },
        TrayMenuItemClicked {
            tray_id: TrayId("main".to_string()),
            item_id: TrayMenuItemId("autostart".to_string()),
        },
        TrayMenuItemClicked {
            tray_id: TrayId("main".to_string()),
            item_id: TrayMenuItemId("nested_action".to_string()),
        },
    ];
    assert_eq!(app.world().resource::<ObservedMenuClicks>().0, expected);
    assert_eq!(app.world().resource::<ReadMenuClicks>().0, expected);

    let all = trays(&mut app);
    assert!(matches!(
        &all[0].menu[1],
        TrayMenuItemKind::Checkbox {
            id,
            checked: true,
            ..
        } if id == &TrayMenuItemId("autostart".to_string())
    ));
}

#[test]
fn disabled_and_unknown_menu_items_ignore_clicks() {
    let mut app = test_app();

    app.world_mut().write_message(CreateTrayRequest {
        id: TrayId("main".to_string()),
        tooltip: "Vmux".to_string(),
        title: None,
        icon_name: None,
        menu: sample_menu(),
    });
    app.update();

    app.world_mut().write_message(InjectTrayMenuClick {
        tray_id: TrayId("main".to_string()),
        item_id: TrayMenuItemId("disabled_action".to_string()),
    });
    app.world_mut().write_message(InjectTrayMenuClick {
        tray_id: TrayId("main".to_string()),
        item_id: TrayMenuItemId("nested_disabled".to_string()),
    });
    app.world_mut().write_message(InjectTrayMenuClick {
        tray_id: TrayId("main".to_string()),
        item_id: TrayMenuItemId("missing".to_string()),
    });
    app.world_mut().write_message(InjectTrayMenuClick {
        tray_id: TrayId("unknown_tray".to_string()),
        item_id: TrayMenuItemId("open".to_string()),
    });
    app.update();

    assert!(app.world().resource::<ObservedMenuClicks>().0.is_empty());
    assert!(app.world().resource::<ReadMenuClicks>().0.is_empty());

    let all = trays(&mut app);
    assert!(matches!(
        &all[0].menu[4],
        TrayMenuItemKind::Submenu { items, .. }
            if matches!(
                &items[1],
                TrayMenuItemKind::Checkbox {
                    id,
                    checked: true,
                    enabled: false,
                    ..
                } if id == &TrayMenuItemId("nested_disabled".to_string())
            )
    ));
}

#[test]
fn icon_click_emits_message_and_observer_only_when_visible() {
    let mut app = test_app();

    app.world_mut().write_message(CreateTrayRequest {
        id: TrayId("main".to_string()),
        tooltip: "Vmux".to_string(),
        title: None,
        icon_name: None,
        menu: Vec::new(),
    });
    app.world_mut().write_message(InjectTrayIconClick {
        id: TrayId("main".to_string()),
    });
    app.update();

    let expected = vec![TrayIconClicked {
        id: TrayId("main".to_string()),
    }];
    assert_eq!(app.world().resource::<ObservedIconClicks>().0, expected);
    assert_eq!(app.world().resource::<ReadIconClicks>().0, expected);

    app.world_mut().write_message(UpdateTrayRequest {
        id: TrayId("main".to_string()),
        tooltip: None,
        title: None,
        visible: Some(false),
        menu: None,
    });
    app.world_mut().write_message(InjectTrayIconClick {
        id: TrayId("main".to_string()),
    });
    app.update();

    assert_eq!(app.world().resource::<ObservedIconClicks>().0.len(), 1);
    assert_eq!(app.world().resource::<ReadIconClicks>().0.len(), 1);
}

#[test]
fn remove_tray_despawns_entity_and_records_remove_action() {
    let mut app = test_app();

    app.world_mut().write_message(CreateTrayRequest {
        id: TrayId("a".to_string()),
        tooltip: "A".to_string(),
        title: None,
        icon_name: None,
        menu: Vec::new(),
    });
    app.world_mut().write_message(CreateTrayRequest {
        id: TrayId("b".to_string()),
        tooltip: "B".to_string(),
        title: None,
        icon_name: None,
        menu: Vec::new(),
    });
    app.update();
    assert_eq!(trays(&mut app).len(), 2);

    app.world_mut().write_message(RemoveTrayRequest {
        id: TrayId("a".to_string()),
    });
    app.world_mut().write_message(RemoveTrayRequest {
        id: TrayId("a".to_string()),
    });
    app.update();

    let remaining = trays(&mut app);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, TrayId("b".to_string()));
    assert_eq!(
        recorded_actions(&mut app).last(),
        Some(&TrayRecordedAction::Remove {
            id: TrayId("a".to_string()),
        })
    );
}

#[test]
fn native_backend_on_worker_thread_manages_entities_without_touching_appkit() {
    let remaining = thread::spawn(|| {
        let mut app = App::new();
        app.add_plugins(TrayPlugin);
        app.world_mut().write_message(CreateTrayRequest {
            id: TrayId("native".to_string()),
            tooltip: "Native".to_string(),
            title: Some("Vmux".to_string()),
            icon_name: Some("terminal".to_string()),
            menu: sample_menu(),
        });
        app.update();
        assert_eq!(trays(&mut app).len(), 1);

        app.world_mut().write_message(RemoveTrayRequest {
            id: TrayId("native".to_string()),
        });
        app.update();
        trays(&mut app).len()
    })
    .join()
    .expect("worker thread completed");

    assert_eq!(remaining, 0);
}

#[test]
fn set_icon_image_validates_payload_and_channel_sender_dispatches_clicks() {
    let mut app = test_app();
    app.add_plugins(TrayPlugin);

    let png = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 1, 2, 3];
    app.world_mut().write_message(CreateTrayRequest {
        id: TrayId("main".to_string()),
        tooltip: "Vmux".to_string(),
        title: None,
        icon_name: None,
        menu: sample_menu(),
    });
    app.world_mut().write_message(SetIconImageRequest {
        id: TrayId("main".to_string()),
        image: IconImage {
            png: png.clone(),
            rgba: Vec::new(),
            width: 0,
            height: 0,
            as_template: true,
        },
    });
    app.update();

    let stored = app
        .world_mut()
        .query::<&IconImage>()
        .single(app.world())
        .expect("IconImage stored on tray entity")
        .clone();
    assert_eq!(stored.png, png);
    assert!(stored.as_template);

    app.world_mut().write_message(SetIconImageRequest {
        id: TrayId("main".to_string()),
        image: IconImage {
            png: vec![1, 2, 3],
            rgba: Vec::new(),
            width: 0,
            height: 0,
            as_template: false,
        },
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&IconImage>()
            .single(app.world())
            .expect("invalid icon ignored")
            .png,
        png
    );

    let sender = app
        .world()
        .resource::<MessageSender<InjectTrayMenuClick>>()
        .clone();
    sender
        .send(InjectTrayMenuClick {
            tray_id: TrayId("main".to_string()),
            item_id: TrayMenuItemId("open".to_string()),
        })
        .expect("channel send");
    app.update();

    assert_eq!(
        app.world().resource::<ReadMenuClicks>().0,
        vec![TrayMenuItemClicked {
            tray_id: TrayId("main".to_string()),
            item_id: TrayMenuItemId("open".to_string()),
        }]
    );
}
