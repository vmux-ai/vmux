use std::sync::atomic::Ordering;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::CloseItemRequest;
use vmux_ecs::{Active, PageMetadata, PageOpenRequest};

use crate::LauncherDismissRequest;
use crate::pane::Pane;
use crate::presentation::{Retiring, Transition};
use crate::tab::{CloseTabRequest, Tab};

use super::super::{CloseRequest, CloseStackReason, CloseStackRequest, Stack, StackPlugin};
use super::{build_hierarchy, close_request_app, test_settings};

#[derive(Resource)]
struct InnerCloses {
    pages: Vec<Entity>,
    accept: bool,
}

fn claim_inner(event: On<CloseItemRequest>, mut closed: ResMut<InnerCloses>) {
    closed.pages.push(event.entity);
    if closed.accept {
        event.event().handled.store(true, Ordering::Release);
    }
}

#[test]
fn startup_page_offers_inner_close_before_protecting_the_last_stack() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        StackPlugin,
    ))
    .add_message::<LauncherDismissRequest>()
    .add_message::<CloseTabRequest>()
    .insert_resource(InnerCloses {
        pages: Vec::new(),
        accept: true,
    })
    .add_observer(claim_inner);
    app.world_mut().spawn(test_settings());
    let url = "file:///repo/README.md";
    let (_, _, stack) = build_hierarchy(&mut app, url);
    let metadata = PageMetadata {
        url: url.to_string(),
        ..Default::default()
    };
    let page = app
        .world_mut()
        .spawn((crate::cef::Browser, metadata.clone(), ChildOf(stack)))
        .id();
    app.world_mut().entity_mut(stack).insert((
        metadata.clone(),
        crate::page_slot::Current {
            surface: Some(page),
            metadata,
        },
    ));
    app.world_mut().write_message(CloseRequest);
    app.update();
    assert_eq!(app.world().resource::<InnerCloses>().pages, [page]);
    assert!(app.world().get_entity(stack).is_ok());
    app.world_mut().resource_mut::<InnerCloses>().accept = false;
    app.world_mut().write_message(CloseRequest);
    app.update();
    assert_eq!(app.world().resource::<InnerCloses>().pages, [page, page]);
    assert!(app.world().get_entity(stack).is_ok());
}

#[test]
fn close_stack_request_despawns_target_keeps_siblings() {
    let mut app = close_request_app();

    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let s1 = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(pane)))
        .id();
    let s2 = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(2), ChildOf(pane)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: s1,
            reason: CloseStackReason::Tidying,
        });
    app.update();

    assert!(app.world().get_entity(s1).is_err(), "target despawned");
    assert!(app.world().get_entity(s2).is_ok(), "sibling kept");
}

#[test]
fn duplicate_close_requests_despawn_a_stack_once() {
    let mut app = close_request_app();

    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let target = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(pane)))
        .id();
    let sibling = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(2), ChildOf(pane)))
        .id();

    let mut requests = app
        .world_mut()
        .resource_mut::<Messages<CloseStackRequest>>();
    requests.write(CloseStackRequest {
        stack: target,
        reason: CloseStackReason::ByUser,
    });
    requests.write(CloseStackRequest {
        stack: target,
        reason: CloseStackReason::ByUser,
    });
    app.update();

    assert!(app.world().get_entity(target).is_err());
    assert!(app.world().get_entity(sibling).is_ok());
}

#[test]
fn closing_every_stack_in_one_frame_creates_one_replacement() {
    let mut app = close_request_app();
    let space = app.world_mut().spawn(crate::space::CurrentSpace).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let first = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(pane)))
        .id();
    let second = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(2), ChildOf(pane)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: second,
            reason: CloseStackReason::ByUser,
        });
    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: first,
            reason: CloseStackReason::ByUser,
        });
    app.update();

    assert!(app.world().get_entity(first).is_err());
    assert!(app.world().get::<Retiring>(second).is_some());
    let replacements = app
        .world()
        .get::<Children>(pane)
        .unwrap()
        .iter()
        .filter(|entity| {
            *entity != first && *entity != second && app.world().get::<Stack>(*entity).is_some()
        })
        .collect::<Vec<_>>();
    assert_eq!(replacements.len(), 1);
    let transition = app.world().get::<Transition>(replacements[0]).unwrap();
    assert_eq!(transition.outgoing, second);
    assert!(app.world().get_entity(transition.outgoing).is_ok());
}

#[test]
fn resetting_a_pane_retains_every_old_stack_until_replacement() {
    let mut app = close_request_app();
    let space = app.world_mut().spawn(crate::space::CurrentSpace).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let outgoing = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(pane)))
        .id();
    let incoming = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt(2),
            Transition::from(outgoing),
            ChildOf(pane),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: incoming,
            reason: CloseStackReason::ResetPane,
        });
    app.update();

    let replacement = app
        .world()
        .get::<Children>(pane)
        .unwrap()
        .iter()
        .find(|entity| *entity != outgoing && *entity != incoming)
        .unwrap();
    let transition = app.world().get::<Transition>(replacement).unwrap();
    assert_eq!(transition.outgoing, outgoing);
    assert!(transition.retire.contains(&outgoing));
    assert!(transition.retire.contains(&incoming));
    assert!(app.world().get::<Retiring>(outgoing).is_some());
    assert!(app.world().get::<Retiring>(incoming).is_some());
}

#[test]
fn closing_a_retained_stack_defers_retirement_to_its_owner() {
    let mut app = close_request_app();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let outgoing = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(pane)))
        .id();
    let incoming = app
        .world_mut()
        .spawn((
            Stack::default(),
            Active,
            LastActivatedAt(2),
            Transition::from(outgoing),
            ChildOf(pane),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: outgoing,
            reason: CloseStackReason::ByUser,
        });
    app.update();

    assert!(app.world().get_entity(outgoing).is_ok());
    assert!(app.world().get::<Retiring>(outgoing).is_some());
    assert_eq!(
        app.world().get::<Transition>(incoming).unwrap().retire,
        [outgoing]
    );
}

#[test]
fn close_request_ignores_an_already_retiring_stack() {
    let mut app = close_request_app();

    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let retiring = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt(2),
            Retiring,
            ChildOf(pane),
        ))
        .id();
    let survivor = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(pane)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: retiring,
            reason: CloseStackReason::ByUser,
        });
    app.update();

    assert!(app.world().get_entity(retiring).is_ok());
    assert!(app.world().get_entity(survivor).is_ok());
    assert_eq!(app.world().get::<Children>(pane).unwrap().iter().count(), 2);
    assert!(
        app.world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .next()
            .is_none()
    );
}

#[test]
fn close_request_ignores_a_stack_inside_a_retiring_tab() {
    let mut app = close_request_app();

    let space = app.world_mut().spawn_empty().id();
    let retiring_tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(2), Retiring, ChildOf(space)))
        .id();
    app.world_mut()
        .spawn((Tab::default(), LastActivatedAt(1), ChildOf(space)));
    let pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(2), ChildOf(retiring_tab)))
        .id();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(2), ChildOf(pane)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack,
            reason: CloseStackReason::ByUser,
        });
    app.update();

    assert!(app.world().get_entity(stack).is_ok());
    assert!(
        app.world_mut()
            .resource_mut::<Messages<CloseTabRequest>>()
            .drain()
            .next()
            .is_none()
    );
    assert!(
        app.world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .next()
            .is_none()
    );
}

#[test]
fn closing_background_tabs_last_stack_targets_its_own_tab() {
    let mut app = close_request_app();

    let space = app.world_mut().spawn(crate::space::CurrentSpace).id();
    let active_tab = app
        .world_mut()
        .spawn((Tab::default(), Active, LastActivatedAt(2), ChildOf(space)))
        .id();
    let active_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(2), ChildOf(active_tab)))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(2), ChildOf(active_pane)));
    let background_tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1), ChildOf(space)))
        .id();
    let background_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(background_tab)))
        .id();
    let background_stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt(1),
            ChildOf(background_pane),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: background_stack,
            reason: CloseStackReason::ByUser,
        });
    app.update();

    let close_requests: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<CloseTabRequest>>()
        .drain()
        .collect();
    assert_eq!(close_requests.len(), 1);
    assert_eq!(close_requests[0].tab, background_tab);
    assert!(app.world().get::<Retiring>(background_stack).is_none());
    assert!(
        app.world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .next()
            .is_none()
    );
}

#[test]
fn tidying_the_last_stack_in_a_pane_leaves_the_pane_alone() {
    let mut app = close_request_app();

    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let only = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(pane)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: only,
            reason: CloseStackReason::Tidying,
        });
    app.update();

    assert!(app.world().get_entity(only).is_ok(), "never empties a pane");
    assert!(app.world().get_entity(pane).is_ok(), "the pane survives");
    assert!(app.world().get_entity(tab).is_ok(), "the tab survives");
    assert!(
        app.world_mut()
            .resource_mut::<Messages<CloseTabRequest>>()
            .drain()
            .next()
            .is_none(),
        "an agent tidying its own stack must not close the user's tab"
    );
}

#[test]
fn closing_an_inactive_stack_by_id_leaves_activation_where_it_was() {
    let mut app = close_request_app();

    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let first = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(pane)))
        .id();
    let middle = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(2), ChildOf(pane)))
        .id();
    let active = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(3), ChildOf(pane)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: middle,
            reason: CloseStackReason::ByUser,
        });
    app.update();

    assert!(
        app.world().get_entity(middle).is_err(),
        "the named stack is the one that dies"
    );
    assert!(app.world().get_entity(first).is_ok());
    assert_eq!(
        app.world().get::<LastActivatedAt>(active).unwrap().0,
        3,
        "closing an inactive stack must not re-stamp the active one"
    );
    assert_eq!(app.world().get::<LastActivatedAt>(first).unwrap().0, 1);
}

#[test]
fn closing_the_active_stack_keeps_it_until_the_successor_is_presented() {
    let mut app = close_request_app();

    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let oldest = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(pane)))
        .id();
    let runner_up = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(2), ChildOf(pane)))
        .id();
    let active = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(3), ChildOf(pane)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: active,
            reason: CloseStackReason::ByUser,
        });
    app.update();

    assert!(app.world().get_entity(active).is_ok());
    assert!(app.world().get::<Retiring>(active).is_some());
    assert_eq!(
        app.world().get::<Transition>(runner_up),
        Some(&Transition::from((active, active, None)))
    );
    let oldest_ts = app.world().get::<LastActivatedAt>(oldest).unwrap().0;
    let runner_up_ts = app.world().get::<LastActivatedAt>(runner_up).unwrap().0;
    assert_eq!(oldest_ts, 1, "the oldest stack must not be activated");
    assert!(
        runner_up_ts > oldest_ts,
        "the most recently used survivor takes over"
    );
}

#[test]
fn closing_an_unpresented_close_successor_preserves_every_close_obligation() {
    let mut app = close_request_app();

    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let visible = app
        .world_mut()
        .spawn((
            Stack::default(),
            crate::page_slot::Current::default(),
            LastActivatedAt(1),
            Retiring,
            ChildOf(pane),
        ))
        .id();
    let pending = app
        .world_mut()
        .spawn((
            Stack::default(),
            crate::page_slot::Current::default(),
            LastActivatedAt(2),
            Transition::from((visible, visible, None)),
            ChildOf(pane),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: pending,
            reason: CloseStackReason::ByUser,
        });
    app.update();

    assert!(app.world().get_entity(visible).is_ok());
    assert!(app.world().get::<Retiring>(visible).is_some());
    assert!(app.world().get::<Retiring>(pending).is_some());
    let replacement = app
        .world()
        .get::<Children>(pane)
        .unwrap()
        .iter()
        .find(|entity| *entity != visible && *entity != pending)
        .unwrap();
    let transition = app.world().get::<Transition>(replacement).unwrap();
    assert_eq!(transition.outgoing, visible);
    assert!(transition.retire.contains(&visible));
    assert!(transition.retire.contains(&pending));
}

#[test]
fn closing_an_unpresented_focus_successor_restores_its_predecessor() {
    let mut app = close_request_app();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let visible = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(pane)))
        .id();
    let pending = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt(2),
            Transition::from(visible),
            ChildOf(pane),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: pending,
            reason: CloseStackReason::ByUser,
        });
    app.update();

    assert!(app.world().get_entity(pending).is_err());
    assert!(app.world().get_entity(visible).is_ok());
    assert!(app.world().get::<Retiring>(visible).is_none());
}
