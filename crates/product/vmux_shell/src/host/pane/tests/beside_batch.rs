use super::*;
use crate::tab::Tab;
use bevy_ecs::relationship::Relationship;
use vmux_api::open_target::PaneDirection;
use vmux_ecs::Active;

#[test]
fn open_beside_reuses_sibling_pane_as_stack() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<OpenBesideRequest>()
        .add_message::<PageOpenRequest>()
        .add_message::<LauncherDismissRequest>()
        .add_plugins(BesideOpenPlugin);
    app.world_mut().spawn(SpawnCounter::default());

    let split = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
        ))
        .id();
    let agent_pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(split),
        ))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ChildOf(agent_pane),
    ));
    let other_pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(split),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: agent_pane,
            direction: Some(PaneDirection::Right),
            url: "file:///x.rs".to_string(),
            request_id: Some([0u8; 16]),
            focus: false,
        });
    app.update();

    assert!(
        app.world().get::<PaneSplit>(agent_pane).is_none(),
        "agent pane must not be split when a sibling exists"
    );
    let kids: Vec<Entity> = app
        .world()
        .get::<Children>(other_pane)
        .map(|c| c.iter().collect())
        .unwrap_or_default();
    let stacks = kids
        .into_iter()
        .filter(|&e| app.world().get::<Stack>(e).is_some())
        .count();
    assert_eq!(
        stacks, 1,
        "page should open as a new stack in the sibling pane"
    );
}

#[test]
fn open_beside_splits_when_no_sibling() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<OpenBesideRequest>()
        .add_message::<PageOpenRequest>()
        .add_message::<LauncherDismissRequest>()
        .add_plugins(BesideOpenPlugin);
    app.world_mut().spawn(SpawnCounter::default());

    let pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(vmux_ecs::UnixMillis::now().0)))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ChildOf(pane),
    ));

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane,
            direction: Some(PaneDirection::Right),
            url: "file:///x.rs".to_string(),
            request_id: Some([0u8; 16]),
            focus: true,
        });
    app.update();

    assert!(
        app.world().get::<PaneSplit>(pane).is_some(),
        "a lone pane should split when there is no sibling"
    );
}

#[test]
fn auto_same_type_adds_tab_without_splitting() {
    let mut app = open_beside_app();
    let space = app.world_mut().spawn((crate::space::Space, Active)).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let browser_pane =
        place_pane_with_url(&mut app, tab, 5, Vec2::new(800.0, 600.0), "https://a.com");

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: browser_pane,
            direction: None,
            url: "https://b.com".into(),
            request_id: Some([0u8; 16]),
            focus: false,
        });
    app.update();

    assert!(
        app.world().get::<PaneSplit>(browser_pane).is_none(),
        "same type must not split"
    );
    let stacks = app
        .world()
        .get::<Children>(browser_pane)
        .map(|c| {
            c.iter()
                .filter(|&e| app.world().get::<Stack>(e).is_some())
                .count()
        })
        .unwrap_or(0);
    assert_eq!(
        stacks, 2,
        "new browser page tabs into the existing browser pane"
    );
}

#[test]
fn auto_batched_files_stack_in_first_file_pane() {
    let mut app = open_beside_app();
    let space = app.world_mut().spawn((crate::space::Space, Active)).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let agent_pane = place_pane_with_url(
        &mut app,
        tab,
        1,
        Vec2::new(800.0, 900.0),
        "vmux://sessions/claude/session",
    );
    place_pane_with_url(
        &mut app,
        tab,
        2,
        Vec2::new(900.0, 400.0),
        "vmux://terminal/123",
    );

    for url in ["file:///repo/a.rs", "file:///repo/b.rs"] {
        app.world_mut()
            .resource_mut::<Messages<OpenBesideRequest>>()
            .write(OpenBesideRequest {
                pane: agent_pane,
                direction: None,
                url: url.into(),
                request_id: Some([0u8; 16]),
                focus: false,
            });
    }
    app.update();

    let requests = page_open_requests(&app);
    let file_stack_parents: Vec<Entity> = requests
        .iter()
        .filter_map(|request| match &request.target {
            PageOpenTarget::Stack(stack) if request.url.starts_with("file:") => app
                .world()
                .get::<ChildOf>(*stack)
                .map(|parent| parent.get()),
            _ => None,
        })
        .collect();

    assert_eq!(file_stack_parents.len(), 2);
    assert_eq!(
        file_stack_parents[0], file_stack_parents[1],
        "same-frame file opens should stack in one file pane"
    );
}

#[test]
fn auto_batched_new_types_split_from_newest_target() {
    let mut app = open_beside_app();
    let space = app.world_mut().spawn((crate::space::Space, Active)).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let agent_pane = place_pane_with_url(
        &mut app,
        tab,
        1,
        Vec2::new(1600.0, 900.0),
        "vmux://sessions/claude/session",
    );

    for (i, url) in [
        "https://github.com/vmux-ai/vmux",
        "file:///repo/crates/vmux_agent/src/plugin.rs",
        "vmux://terminal/",
    ]
    .into_iter()
    .enumerate()
    {
        app.world_mut()
            .resource_mut::<Messages<OpenBesideRequest>>()
            .write(OpenBesideRequest {
                pane: agent_pane,
                direction: None,
                url: url.into(),
                request_id: Some([i as u8; 16]),
                focus: false,
            });
    }
    app.update();

    let requests = page_open_requests(&app);
    let parent_for = |prefix: &str| -> Entity {
        requests
            .iter()
            .find_map(|request| match &request.target {
                PageOpenTarget::Stack(stack) if request.url.starts_with(prefix) => app
                    .world()
                    .get::<ChildOf>(*stack)
                    .map(|parent| parent.get()),
                _ => None,
            })
            .unwrap()
    };
    let browser_parent = parent_for("https:");
    let file_parent = parent_for("file:");
    let terminal_parent = parent_for("vmux://terminal/");

    for parent in [browser_parent, file_parent, terminal_parent] {
        assert!(
            app.world().get::<PaneSplit>(parent).is_none(),
            "new stack must live in a leaf pane, not directly under a split"
        );
    }

    let browser_split = app.world().get::<ChildOf>(browser_parent).unwrap().get();
    let file_split = app.world().get::<ChildOf>(file_parent).unwrap().get();
    assert_eq!(
        app.world().get::<ChildOf>(terminal_parent).unwrap().get(),
        file_split
    );
    assert_eq!(
        app.world().get::<ChildOf>(file_split).unwrap().get(),
        browser_split
    );
    assert_eq!(
        app.world().get::<PaneSplit>(agent_pane).unwrap().direction,
        PaneSplitDirection::Row
    );
    assert_eq!(
        app.world()
            .get::<PaneSplit>(browser_split)
            .unwrap()
            .direction,
        PaneSplitDirection::Column
    );
    assert_eq!(
        app.world().get::<PaneSplit>(file_split).unwrap().direction,
        PaneSplitDirection::Row
    );
}

#[test]
fn auto_batched_new_browser_stacks_in_existing_browser_bucket_after_other_work() {
    let mut app = open_beside_app();
    let space = app.world_mut().spawn((crate::space::Space, Active)).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let agent_pane = place_pane_with_url(
        &mut app,
        tab,
        1,
        Vec2::new(1600.0, 900.0),
        "vmux://sessions/claude/session",
    );

    for (i, url) in [
        "https://github.com/vmux-ai/vmux/pull/221",
        "file:///repo/crates/vmux_agent/src/plugin.rs",
        "file:///repo/crates/vmux_layout/src/pane.rs",
        "vmux://terminal/",
        "https://github.com/vmux-ai/vmux/actions/runs/28544986467",
    ]
    .into_iter()
    .enumerate()
    {
        app.world_mut()
            .resource_mut::<Messages<OpenBesideRequest>>()
            .write(OpenBesideRequest {
                pane: agent_pane,
                direction: None,
                url: url.into(),
                request_id: Some([i as u8; 16]),
                focus: false,
            });
    }
    app.update();

    let requests = page_open_requests(&app);
    let parent_for_url = |url: &str| -> Entity {
        requests
            .iter()
            .find_map(|request| match &request.target {
                PageOpenTarget::Stack(stack) if request.url == url => app
                    .world()
                    .get::<ChildOf>(*stack)
                    .map(|parent| parent.get()),
                _ => None,
            })
            .unwrap()
    };
    let pr_parent = parent_for_url("https://github.com/vmux-ai/vmux/pull/221");
    let ci_parent = parent_for_url("https://github.com/vmux-ai/vmux/actions/runs/28544986467");
    let terminal_parent = parent_for_url("vmux://terminal/");

    assert_eq!(
        ci_parent, pr_parent,
        "new CI browser page should tab into the existing browser pane"
    );
    assert_ne!(ci_parent, terminal_parent);
}

#[test]
fn auto_batched_new_browser_stacks_after_nonbrowser_tab_reuse() {
    let mut app = open_beside_app();
    let space = app.world_mut().spawn((crate::space::Space, Active)).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let agent_pane = place_pane_with_url(
        &mut app,
        tab,
        1,
        Vec2::new(1600.0, 900.0),
        "vmux://sessions/claude/session",
    );

    for (i, url) in [
        "https://github.com/vmux-ai/vmux/pull/221",
        "file:///repo/crates/vmux_agent/src/plugin.rs",
        "vmux://terminal/",
        "https://github.com/vmux-ai/vmux/actions/runs/28544986467",
        "file:///repo/crates/vmux_layout/src/pane.rs",
        "https://github.com/vmux-ai/vmux/pull/221/files",
    ]
    .into_iter()
    .enumerate()
    {
        app.world_mut()
            .resource_mut::<Messages<OpenBesideRequest>>()
            .write(OpenBesideRequest {
                pane: agent_pane,
                direction: None,
                url: url.into(),
                request_id: Some([i as u8; 16]),
                focus: false,
            });
    }
    app.update();

    let requests = page_open_requests(&app);
    let parent_for_url = |url: &str| -> Entity {
        requests
            .iter()
            .find_map(|request| match &request.target {
                PageOpenTarget::Stack(stack) if request.url == url => app
                    .world()
                    .get::<ChildOf>(*stack)
                    .map(|parent| parent.get()),
                _ => None,
            })
            .unwrap()
    };
    let ci_parent = parent_for_url("https://github.com/vmux-ai/vmux/actions/runs/28544986467");
    let files_parent = parent_for_url("https://github.com/vmux-ai/vmux/pull/221/files");

    assert_eq!(
        files_parent, ci_parent,
        "browser pages after file tab reuse should stack in the newest browser pane"
    );
}

#[test]
fn auto_file_bucket_stays_reusable_after_multiple_file_tabs() {
    let mut app = open_beside_app();
    let space = app.world_mut().spawn((crate::space::Space, Active)).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let agent_pane = place_pane_with_url(
        &mut app,
        tab,
        1,
        Vec2::new(1600.0, 900.0),
        "vmux://sessions/claude/session",
    );

    for (i, url) in [
        "https://github.com/vmux-ai/vmux/pull/221",
        "file:///repo/crates/vmux_agent/src/plugin.rs",
        "file:///repo/crates/vmux_layout/src/pane.rs",
        "vmux://terminal/",
        "file:///repo/crates/vmux_layout/src/placement.rs",
    ]
    .into_iter()
    .enumerate()
    {
        app.world_mut()
            .resource_mut::<Messages<OpenBesideRequest>>()
            .write(OpenBesideRequest {
                pane: agent_pane,
                direction: None,
                url: url.into(),
                request_id: Some([i as u8; 16]),
                focus: false,
            });
        app.update();
        materialize_page_metadata(&mut app);
    }

    let requests = page_open_requests(&app);
    let parent_for_url = |url: &str| -> Entity {
        requests
            .iter()
            .find_map(|request| match &request.target {
                PageOpenTarget::Stack(stack) if request.url == url => app
                    .world()
                    .get::<ChildOf>(*stack)
                    .map(|parent| parent.get()),
                _ => None,
            })
            .unwrap()
    };
    let plugin_parent = parent_for_url("file:///repo/crates/vmux_agent/src/plugin.rs");
    let pane_parent = parent_for_url("file:///repo/crates/vmux_layout/src/pane.rs");
    let placement_parent = parent_for_url("file:///repo/crates/vmux_layout/src/placement.rs");
    let terminal_parent = parent_for_url("vmux://terminal/");

    assert_eq!(pane_parent, plugin_parent);
    assert_eq!(
        placement_parent, plugin_parent,
        "later files should reuse the existing file pane even after it has multiple file tabs"
    );
    assert_eq!(
        app.world().get::<ChildOf>(terminal_parent).unwrap().get(),
        app.world().get::<ChildOf>(plugin_parent).unwrap().get(),
        "terminal should split the current file tail"
    );
}

#[test]
fn auto_terminal_splits_current_file_tail_after_file_bucket_reuse() {
    let mut app = open_beside_app();
    let space = app.world_mut().spawn((crate::space::Space, Active)).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let agent_pane = place_pane_with_url(
        &mut app,
        tab,
        1,
        Vec2::new(1600.0, 900.0),
        "vmux://sessions/claude/session",
    );

    for (i, url) in [
        "https://github.com/vmux-ai/vmux/pull/221",
        "file:///repo/crates/vmux_layout/src/pane.rs",
        "file:///repo/crates/vmux_agent/src/plugin.rs",
    ]
    .into_iter()
    .enumerate()
    {
        app.world_mut()
            .resource_mut::<Messages<OpenBesideRequest>>()
            .write(OpenBesideRequest {
                pane: agent_pane,
                direction: None,
                url: url.into(),
                request_id: Some([i as u8; 16]),
                focus: false,
            });
        app.update();
        materialize_page_metadata(&mut app);
    }

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: agent_pane,
            direction: None,
            url: "vmux://terminal/".into(),
            request_id: Some([9; 16]),
            focus: false,
        });
    app.update();

    let requests = page_open_requests(&app);
    let parent_for_url = |url: &str| -> Entity {
        requests
            .iter()
            .find_map(|request| match &request.target {
                PageOpenTarget::Stack(stack) if request.url == url => app
                    .world()
                    .get::<ChildOf>(*stack)
                    .map(|parent| parent.get()),
                _ => None,
            })
            .unwrap()
    };
    let pr_parent = parent_for_url("https://github.com/vmux-ai/vmux/pull/221");
    let plugin_parent = parent_for_url("file:///repo/crates/vmux_agent/src/plugin.rs");
    let terminal_parent = parent_for_url("vmux://terminal/");

    assert_eq!(
        app.world().get::<ChildOf>(terminal_parent).unwrap().get(),
        app.world().get::<ChildOf>(plugin_parent).unwrap().get(),
        "terminal should split the current file tail"
    );
    assert_ne!(
        app.world().get::<ChildOf>(terminal_parent).unwrap().get(),
        app.world().get::<ChildOf>(pr_parent).unwrap().get()
    );
}
