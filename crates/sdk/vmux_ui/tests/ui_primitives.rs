use std::time::Duration;

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ecs::time::{Clock, ClockAdvanced, TimePlugin};
use vmux_ecs::{Active, Order};
use vmux_ui::widgets::{
    KanbanAddCardRequest, KanbanCardEntry, KanbanCardOrder, KanbanMoveCardRequest, KanbanPlugin,
    KanbanRemoveCardRequest, PaletteCloseRequest, PaletteOpenRequest, PalettePlugin,
    PaletteQueryRequest, PaletteState, PaletteStepDirection, PaletteStepSelectionRequest,
    SplitPaneKey, SplitPlugin, SplitRatio, SplitResetRequest, SplitResizeRequest,
    TabActivateRequest, TabCloseRequest, TabEntry, TabOpenRequest, TabReorderRequest, TabsPlugin,
    ToastDismissAllRequest, ToastDismissRequest, ToastEntry, ToastPlugin, ToastPushRequest,
    ToastTone, TreeCollapseAllRequest, TreeExpanded, TreeNodeKey, TreePlugin,
    TreeSetExpandedRequest, TreeToggleExpandRequest,
};

#[test]
fn toast_plugin_pushes_dedupes_dismisses_and_expires_via_clock() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, ToastPlugin));
    app.insert_resource(Clock::from(1_000));

    app.world_mut().write_message(ToastPushRequest {
        id: Some("save".into()),
        title: "Saved".into(),
        detail: None,
        tone: ToastTone::Success,
        action_label: None,
        ttl_ms: Some(3_000),
    });
    app.world_mut().write_message(ToastPushRequest {
        id: Some("sticky".into()),
        title: "Sticky".into(),
        detail: Some("Manual dismiss".into()),
        tone: ToastTone::Warning,
        action_label: Some("Undo".into()),
        ttl_ms: None,
    });
    app.update();

    let count = app
        .world_mut()
        .query::<&ToastEntry>()
        .iter(app.world())
        .count();
    assert_eq!(count, 2);

    let _ = ClockAdvanced::from((
        app.world().resource::<Clock>(),
        Duration::from_millis(3_500),
    ));
    app.update();
    let remaining: Vec<String> = app
        .world_mut()
        .query::<&ToastEntry>()
        .iter(app.world())
        .map(|entry| entry.id.clone())
        .collect();
    assert_eq!(remaining, vec!["sticky"]);

    app.world_mut().write_message(ToastDismissRequest {
        id: "sticky".into(),
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&ToastEntry>()
            .iter(app.world())
            .count(),
        0
    );

    app.world_mut().write_message(ToastPushRequest {
        id: None,
        title: "One".into(),
        detail: None,
        tone: ToastTone::Info,
        action_label: None,
        ttl_ms: None,
    });
    app.update();
    app.world_mut().write_message(ToastDismissAllRequest);
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&ToastEntry>()
            .iter(app.world())
            .count(),
        0
    );
}

#[test]
fn tabs_plugin_opens_activates_transfers_focus_on_close_and_reorders() {
    let mut app = App::new();
    app.add_plugins(TabsPlugin);

    for (id, label, closable, activate) in [
        ("a", "Alpha", false, true),
        ("b", "Beta", true, true),
        ("c", "Gamma", true, false),
    ] {
        app.world_mut().write_message(TabOpenRequest {
            id: id.into(),
            label: label.into(),
            closable,
            badge: None,
            activate,
        });
        app.update();
    }

    let active = app
        .world_mut()
        .query_filtered::<&TabEntry, With<Active>>()
        .single(app.world())
        .unwrap()
        .id
        .clone();
    assert_eq!(active, "b");

    app.world_mut()
        .write_message(TabCloseRequest { id: "b".into() });
    app.update();
    let next_active = app
        .world_mut()
        .query_filtered::<&TabEntry, With<Active>>()
        .single(app.world())
        .unwrap()
        .id
        .clone();
    assert_eq!(next_active, "c");

    app.world_mut()
        .write_message(TabCloseRequest { id: "a".into() });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&TabEntry>()
            .iter(app.world())
            .count(),
        2
    );

    app.world_mut().write_message(TabReorderRequest {
        id: "c".into(),
        target_index: 0,
    });
    app.world_mut()
        .write_message(TabActivateRequest { id: "a".into() });
    app.update();

    let mut ordered: Vec<(u32, String)> = app
        .world_mut()
        .query::<(&Order, &TabEntry)>()
        .iter(app.world())
        .map(|(o, t)| (o.0, t.id.clone()))
        .collect();
    ordered.sort_by_key(|(o, _)| *o);
    assert_eq!(ordered, vec![(0, "c".into()), (1, "a".into())]);
}

#[test]
fn tree_split_kanban_and_palette_plugins_manage_canonical_ecs_state() {
    let mut app = App::new();
    app.add_plugins((TreePlugin, SplitPlugin, KanbanPlugin, PalettePlugin));

    let node = app
        .world_mut()
        .spawn(TreeNodeKey { id: "root".into() })
        .id();
    app.world_mut()
        .write_message(TreeToggleExpandRequest { id: "root".into() });
    app.update();
    assert!(app.world().entity(node).contains::<TreeExpanded>());
    app.world_mut().write_message(TreeCollapseAllRequest);
    app.update();
    assert!(!app.world().entity(node).contains::<TreeExpanded>());
    app.world_mut().write_message(TreeSetExpandedRequest {
        id: "root".into(),
        expanded: true,
    });
    app.update();
    assert!(app.world().entity(node).contains::<TreeExpanded>());

    let pane = app
        .world_mut()
        .spawn((
            SplitPaneKey { id: "main".into() },
            SplitRatio {
                ratio: 0.5,
                default_ratio: 0.4,
                min_ratio: 0.2,
                max_ratio: 0.8,
            },
        ))
        .id();
    app.world_mut().write_message(SplitResizeRequest {
        id: "main".into(),
        ratio: 0.99,
    });
    app.update();
    assert_eq!(app.world().get::<SplitRatio>(pane).unwrap().ratio, 0.8);
    app.world_mut()
        .write_message(SplitResetRequest { id: "main".into() });
    app.update();
    assert_eq!(app.world().get::<SplitRatio>(pane).unwrap().ratio, 0.4);

    app.world_mut().write_message(KanbanAddCardRequest {
        id: "c1".into(),
        column_id: "todo".into(),
        title: "First".into(),
    });
    app.world_mut().write_message(KanbanAddCardRequest {
        id: "c2".into(),
        column_id: "done".into(),
        title: "Second".into(),
    });
    app.world_mut().write_message(KanbanAddCardRequest {
        id: "c3".into(),
        column_id: "done".into(),
        title: "Third".into(),
    });
    app.update();
    app.world_mut().write_message(KanbanMoveCardRequest {
        card_id: "c1".into(),
        target_column_id: "done".into(),
        target_index: 0,
    });
    app.world_mut().write_message(KanbanRemoveCardRequest {
        card_id: "c2".into(),
    });
    app.update();
    let mut done_cards: Vec<(u32, String)> = app
        .world_mut()
        .query::<(&KanbanCardEntry, &KanbanCardOrder)>()
        .iter(app.world())
        .filter(|(c, _)| c.column_id == "done")
        .map(|(c, o)| (o.0, c.id.clone()))
        .collect();
    done_cards.sort_by_key(|(o, _)| *o);
    assert_eq!(done_cards, vec![(0, "c1".into()), (1, "c3".into())]);

    app.world_mut().write_message(PaletteOpenRequest {
        initial_query: Some("open".into()),
        item_count: 3,
    });
    app.update();
    assert!(
        app.world_mut()
            .query::<&PaletteState>()
            .single(app.world())
            .unwrap()
            .open
    );
    app.world_mut().write_message(PaletteStepSelectionRequest {
        direction: PaletteStepDirection::Previous,
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&PaletteState>()
            .single(app.world())
            .unwrap()
            .selected_index,
        2
    );
    app.world_mut().write_message(PaletteQueryRequest {
        query: "run".into(),
        item_count: 2,
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&PaletteState>()
            .single(app.world())
            .unwrap()
            .selected_index,
        0
    );
    app.world_mut().write_message(PaletteCloseRequest);
    app.update();
    assert!(
        !app.world_mut()
            .query::<&PaletteState>()
            .single(app.world())
            .unwrap()
            .open
    );
}

#[test]
fn tabs_same_frame_multi_close_and_open_keep_invariants_without_panicking() {
    let mut app = App::new();
    app.add_plugins(TabsPlugin);

    app.world_mut().write_message(TabOpenRequest {
        id: "a".into(),
        label: "A".into(),
        closable: true,
        badge: None,
        activate: true,
    });
    app.world_mut().write_message(TabOpenRequest {
        id: "a".into(),
        label: "A2".into(),
        closable: true,
        badge: None,
        activate: true,
    });
    app.world_mut().write_message(TabOpenRequest {
        id: "b".into(),
        label: "B".into(),
        closable: true,
        badge: None,
        activate: true,
    });
    app.world_mut().write_message(TabOpenRequest {
        id: "c".into(),
        label: "C".into(),
        closable: true,
        badge: None,
        activate: false,
    });
    app.update();

    let count = app
        .world_mut()
        .query::<&TabEntry>()
        .iter(app.world())
        .count();
    assert_eq!(count, 3);
    let active: Vec<String> = app
        .world_mut()
        .query_filtered::<&TabEntry, With<Active>>()
        .iter(app.world())
        .map(|entry| entry.id.clone())
        .collect();
    assert_eq!(active, vec!["b".to_string()]);

    app.world_mut()
        .write_message(TabCloseRequest { id: "a".into() });
    app.world_mut()
        .write_message(TabCloseRequest { id: "b".into() });
    app.world_mut()
        .write_message(TabCloseRequest { id: "b".into() });
    app.update();

    let active_after: Vec<String> = app
        .world_mut()
        .query_filtered::<&TabEntry, With<Active>>()
        .iter(app.world())
        .map(|entry| entry.id.clone())
        .collect();
    assert_eq!(active_after, vec!["c".to_string()]);
}

#[test]
fn toast_deduplicates_same_frame_push_and_dismiss_without_panicking() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, ToastPlugin));
    for title in ["first", "second"] {
        app.world_mut().write_message(ToastPushRequest {
            id: Some("dup".into()),
            title: title.into(),
            detail: None,
            tone: ToastTone::Info,
            action_label: None,
            ttl_ms: Some(3_000),
        });
    }
    app.update();
    let entries: Vec<String> = app
        .world_mut()
        .query::<&ToastEntry>()
        .iter(app.world())
        .map(|t| t.title.clone())
        .collect();
    assert_eq!(entries, vec!["second".to_string()]);

    app.world_mut()
        .write_message(ToastDismissRequest { id: "dup".into() });
    app.world_mut()
        .write_message(ToastDismissRequest { id: "dup".into() });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&ToastEntry>()
            .iter(app.world())
            .count(),
        0
    );
}

#[test]
fn split_handles_nan_bounds_and_default_ratio_without_panicking() {
    let mut app = App::new();
    app.add_plugins(SplitPlugin);
    let pane = app
        .world_mut()
        .spawn((
            SplitPaneKey { id: "main".into() },
            SplitRatio {
                ratio: 0.5,
                min_ratio: f32::NAN,
                max_ratio: f32::NAN,
                default_ratio: f32::NAN,
            },
        ))
        .id();
    app.world_mut().write_message(SplitResizeRequest {
        id: "main".into(),
        ratio: 0.6,
    });
    app.update();
    assert!((app.world().get::<SplitRatio>(pane).unwrap().ratio - 0.6).abs() < 1e-4);

    app.world_mut()
        .write_message(SplitResetRequest { id: "main".into() });
    app.update();
    assert!((app.world().get::<SplitRatio>(pane).unwrap().ratio - 0.5).abs() < 1e-4);
}
