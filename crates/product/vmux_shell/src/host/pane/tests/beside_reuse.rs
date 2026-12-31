use super::*;
use crate::tab::Tab;
use bevy_ecs::relationship::Relationship;
use vmux_api::open_target::PaneDirection;
use vmux_contract::PageOpenTask;
use vmux_ecs::{Active, PageOpenId};

#[test]
fn auto_first_file_splits_terminal_when_terminal_is_newer() {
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
    let browser_pane = place_pane_with_url(
        &mut app,
        tab,
        10,
        Vec2::new(900.0, 400.0),
        "https://news.ycombinator.com/news",
    );
    let terminal_pane = place_pane_with_url(
        &mut app,
        tab,
        20,
        Vec2::new(900.0, 400.0),
        "vmux://terminal/",
    );

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: agent_pane,
            direction: None,
            url: "file:///repo/README.md".into(),
            request_id: Some([9; 16]),
            focus: false,
        });
    app.update();

    let requests = page_open_requests(&app);
    let file_parent = requests
        .iter()
        .find_map(|request| match &request.target {
            PageOpenTarget::Stack(stack) if request.url == "file:///repo/README.md" => app
                .world()
                .get::<ChildOf>(*stack)
                .map(|parent| parent.get()),
            _ => None,
        })
        .unwrap();

    assert_eq!(
        app.world().get::<ChildOf>(file_parent).unwrap().get(),
        terminal_pane,
        "first file should split the newest terminal pane"
    );
    assert!(
        app.world().get::<PaneSplit>(browser_pane).is_none(),
        "browser pane must not split for first file"
    );
}

#[test]
fn auto_browser_open_after_files_becomes_anchor_for_terminal() {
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
        "file:///repo/.git/HEAD",
        "file:///repo/.git/refs/heads/main",
        "https://news.ycombinator.com/news",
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
    let file_parent = parent_for_url("file:///repo/.git/refs/heads/main");
    let browser_parent = parent_for_url("https://news.ycombinator.com/news");
    let terminal_parent = parent_for_url("vmux://terminal/");
    let terminal_split = app.world().get::<ChildOf>(terminal_parent).unwrap().get();

    assert_eq!(
        terminal_split,
        app.world().get::<ChildOf>(browser_parent).unwrap().get(),
        "terminal should split the browser pane when the browser opened after files"
    );
    assert_ne!(
        terminal_split,
        app.world().get::<ChildOf>(file_parent).unwrap().get(),
        "terminal must not split the older file pane"
    );
}

#[test]
fn auto_file_after_terminal_stacks_in_existing_file_bucket() {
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
        "file:///repo/.git/HEAD",
        "file:///repo/.git/refs/heads/main",
        "https://news.ycombinator.com/news",
        "vmux://terminal/",
        "file:///repo/README.md",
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
    let stale_file_parent = parent_for_url("file:///repo/.git/refs/heads/main");
    let terminal_parent = parent_for_url("vmux://terminal/");
    let readme_parent = parent_for_url("file:///repo/README.md");

    assert_eq!(
        readme_parent, stale_file_parent,
        "README should tab into the existing file pane"
    );
    assert_ne!(
        readme_parent, terminal_parent,
        "README must not tab into the terminal pane"
    );
}

#[test]
fn auto_duplicate_url_reuses_pending_open_in_same_batch() {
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

    for i in 0..2 {
        app.world_mut()
            .resource_mut::<Messages<OpenBesideRequest>>()
            .write(OpenBesideRequest {
                pane: agent_pane,
                direction: None,
                url: "https://github.com/vmux-ai/vmux/pull/221".into(),
                request_id: Some([i; 16]),
                focus: false,
            });
    }
    app.update();

    let requests = page_open_requests(&app);
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.url == "https://github.com/vmux-ai/vmux/pull/221")
            .count(),
        1
    );
}

#[test]
fn auto_duplicate_url_reuses_pending_page_open_task() {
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

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: agent_pane,
            direction: None,
            url: "https://github.com/vmux-ai/vmux/pull/221".into(),
            request_id: Some([0; 16]),
            focus: false,
        });
    app.update();

    let first_stack = page_open_requests(&app)
        .iter()
        .find_map(|request| match request.target {
            PageOpenTarget::Stack(stack)
                if request.url == "https://github.com/vmux-ai/vmux/pull/221" =>
            {
                Some(stack)
            }
            _ => None,
        })
        .unwrap();
    app.world_mut().spawn(PageOpenTask {
        id: PageOpenId::new(),
        stack: first_stack,
        url: "https://github.com/vmux-ai/vmux/pull/221".into(),
        request_id: None,
    });

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: agent_pane,
            direction: None,
            url: "https://github.com/vmux-ai/vmux/pull/221".into(),
            request_id: Some([1; 16]),
            focus: false,
        });
    app.update();

    let requests = page_open_requests(&app);
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.url == "https://github.com/vmux-ai/vmux/pull/221")
            .count(),
        1
    );
}

#[test]
fn direction_batched_new_type_uses_split_target_size() {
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

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: agent_pane,
            direction: Some(PaneDirection::Right),
            url: "file:///repo/crates/vmux_agent/src/plugin.rs".into(),
            request_id: Some([0u8; 16]),
            focus: false,
        });
    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: agent_pane,
            direction: None,
            url: "vmux://terminal/".into(),
            request_id: Some([1u8; 16]),
            focus: false,
        });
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
    let file_parent = parent_for("file:");
    let terminal_parent = parent_for("vmux://terminal/");
    let file_split = app.world().get::<ChildOf>(file_parent).unwrap().get();

    assert_eq!(
        app.world().get::<ChildOf>(terminal_parent).unwrap().get(),
        file_split
    );
    assert_eq!(
        app.world().get::<PaneSplit>(file_split).unwrap().direction,
        PaneSplitDirection::Column,
        "the forced-right target is 800x900, so the next pane should split it vertically"
    );
}

#[test]
fn auto_new_type_splits_anchor() {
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
        place_pane_with_url(&mut app, tab, 5, Vec2::new(1600.0, 900.0), "https://a.com");

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: browser_pane,
            direction: None,
            url: "file:///x.rs".into(),
            request_id: Some([0u8; 16]),
            focus: false,
        });
    app.update();

    let split = app
        .world()
        .get::<PaneSplit>(browser_pane)
        .expect("a new file type must split the anchor");
    assert_eq!(
        split.direction,
        PaneSplitDirection::Row,
        "wide anchor splits along its longer (x) side => Row"
    );
}

#[test]
fn auto_reuse_focuses_existing_url_without_new_stack() {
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
    let before = app
        .world_mut()
        .query_filtered::<Entity, With<Stack>>()
        .iter(app.world())
        .count();

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: browser_pane,
            direction: None,
            url: "https://a.com".into(),
            request_id: Some([0u8; 16]),
            focus: true,
        });
    app.update();

    let after = app
        .world_mut()
        .query_filtered::<Entity, With<Stack>>()
        .iter(app.world())
        .count();
    assert_eq!(
        after, before,
        "reuse focuses the existing page; no new stack spawned"
    );
    assert!(
        app.world().get::<PaneSplit>(browser_pane).is_none(),
        "reuse must not split"
    );
}

#[test]
fn auto_reuse_focuses_existing_file_with_different_fragment() {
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
    let file_pane = place_pane_with_url(
        &mut app,
        tab,
        5,
        Vec2::new(800.0, 600.0),
        "file:///repo/src/main.rs#L10",
    );
    let before = app
        .world_mut()
        .query_filtered::<Entity, With<Stack>>()
        .iter(app.world())
        .count();

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: file_pane,
            direction: None,
            url: "file:///repo/src/main.rs#L42".into(),
            request_id: Some([0u8; 16]),
            focus: true,
        });
    app.update();

    let after = app
        .world_mut()
        .query_filtered::<Entity, With<Stack>>()
        .iter(app.world())
        .count();
    assert_eq!(
        after, before,
        "same file with a new fragment focuses the existing page"
    );
}

#[test]
fn auto_reuse_file_with_different_fragment_navigates_existing_stack() {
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
    let file_pane = place_pane_with_url(
        &mut app,
        tab,
        5,
        Vec2::new(800.0, 600.0),
        "file:///repo/src/main.rs#L10",
    );
    let stack = stack_in_pane(&app, file_pane);

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: file_pane,
            direction: None,
            url: "file:///repo/src/main.rs#L42".into(),
            request_id: Some([0u8; 16]),
            focus: false,
        });
    app.update();

    let opens = page_open_requests(&app);
    assert_eq!(opens.len(), 1);
    match &opens[0] {
        PageOpenRequest {
            target: PageOpenTarget::Stack(target),
            url,
            ..
        } => {
            assert_eq!(*target, stack);
            assert_eq!(url, "file:///repo/src/main.rs#L42");
        }
        other => panic!("expected PageOpenRequest for existing stack, got {other:?}"),
    }
}

#[test]
fn explicit_direction_reuse_focuses_existing_file_with_different_fragment() {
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
    let file_pane = place_pane_with_url(
        &mut app,
        tab,
        5,
        Vec2::new(800.0, 600.0),
        "file:///repo/src/main.rs#L10",
    );
    let before = app
        .world_mut()
        .query_filtered::<Entity, With<Stack>>()
        .iter(app.world())
        .count();

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: file_pane,
            direction: Some(PaneDirection::Right),
            url: "file:///repo/src/main.rs#L42".into(),
            request_id: Some([0u8; 16]),
            focus: true,
        });
    app.update();

    let after = app
        .world_mut()
        .query_filtered::<Entity, With<Stack>>()
        .iter(app.world())
        .count();
    assert_eq!(
        after, before,
        "reuse wins before explicit direction can create a duplicate"
    );
    assert!(
        app.world().get::<PaneSplit>(file_pane).is_none(),
        "reuse must not split the existing pane"
    );
}

#[test]
fn reuse_with_focus_false_does_not_activate_existing_tab() {
    let mut app = open_beside_app();
    let space = app.world_mut().spawn((crate::space::Space, Active)).id();
    let old_tab = app
        .world_mut()
        .spawn((Tab::default(), Active, LastActivatedAt(1), ChildOf(space)))
        .id();
    let active_tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(10), ChildOf(space)))
        .id();
    let file_pane = place_pane_with_url(
        &mut app,
        old_tab,
        5,
        Vec2::new(800.0, 600.0),
        "file:///repo/src/main.rs#L10",
    );
    place_pane_with_url(
        &mut app,
        active_tab,
        6,
        Vec2::new(800.0, 600.0),
        "https://active.example",
    );

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: file_pane,
            direction: None,
            url: "file:///repo/src/main.rs#L42".into(),
            request_id: Some([0u8; 16]),
            focus: false,
        });
    app.update();

    assert_eq!(app.world().get::<LastActivatedAt>(old_tab).unwrap().0, 1);
    assert_eq!(
        app.world().get::<LastActivatedAt>(active_tab).unwrap().0,
        10
    );
}
