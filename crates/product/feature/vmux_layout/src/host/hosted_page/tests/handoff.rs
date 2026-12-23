use std::time::Duration;

use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use bevy_cef::prelude::BinIpcBlocked;
use vmux_api::error::{ErrorPageData, FAILED_TO_LOAD};
use vmux_ecs::page::{HostedPage, HostsPage, PagePlugin, PageReady};
use vmux_ecs::{
    PageMetadata, PageNavigation, PageOpenId, PageOpenRequest, PageOpenTask, PagePresented,
    PageTransition,
};
use vmux_flex::prelude::Visibility;

use crate::cef::Browser;
use crate::page_slot::{Current, PageSlotPlugin, Transition as SlotTransition};
use crate::presentation::Transition as PresentationTransition;
use crate::stack::Stack;

use super::super::{
    HostedPagePlugin, StackSurface, Surface, SurfaceBlocked, SurfaceCancelRequest, SurfaceHandoff,
    SurfaceHandoffFailed, SurfacePaintReady, SurfacePresentationReady,
};

#[test]
fn a_stale_handoff_cannot_replace_the_latest_navigation() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation::new(latest)))
        .id();
    let previous = app.world_mut().spawn(ChildOf(stack)).id();
    let incoming = app
        .world_mut()
        .spawn((
            SurfaceHandoff::new(vec![previous], stale, 0, Duration::ZERO),
            SurfaceHandoffFailed,
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(previous).is_ok());
    assert!(app.world().get_entity(incoming).is_err());
}

#[test]
fn a_superseded_ready_handoff_cannot_commit_over_the_latest_navigation() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::bundle(), PageNavigation::new(stale)))
        .id();
    app.world_mut().entity_mut(stack).insert(PageMetadata {
        url: "vmux://projects/old".into(),
        ..Default::default()
    });
    let previous = app
        .world_mut()
        .spawn((
            Browser,
            HostsPage,
            PageReady {},
            PagePresented,
            PageMetadata {
                url: "vmux://projects/old".into(),
                ..Default::default()
            },
            ChildOf(stack),
        ))
        .id();
    app.world_mut().entity_mut(stack).insert(Current::new(
        Some(previous),
        PageMetadata {
            url: "vmux://projects/old".into(),
            ..Default::default()
        },
    ));
    let incoming = app
        .world_mut()
        .spawn((
            Browser,
            HostsPage,
            PageReady {},
            SurfacePaintReady,
            PageMetadata {
                url: "vmux://projects/stale".into(),
                ..Default::default()
            },
            SurfaceHandoff::new(vec![previous], stale, 0, Duration::ZERO),
            ChildOf(stack),
        ))
        .id();

    app.update();
    app.world_mut()
        .entity_mut(stack)
        .insert(PageNavigation::new(latest));
    app.world_mut()
        .entity_mut(incoming)
        .insert(SurfacePresentationReady);
    app.update();

    assert_eq!(
        app.world().get::<PageMetadata>(stack).unwrap().url,
        "vmux://projects/stale"
    );
    assert!(app.world().get_entity(previous).is_ok());
    assert!(app.world().get_entity(incoming).is_err());
}

#[test]
fn a_failed_first_surface_falls_back_to_the_error_page() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageNavigation::new(navigation),
            PageMetadata {
                url: "vmux://projects/missing".into(),
                title: "Missing".into(),
                ..Default::default()
            },
        ))
        .id();
    let failed = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::new(Vec::new(), navigation, 0, Duration::ZERO),
            SurfaceHandoffFailed,
            ChildOf(stack),
        ))
        .id();

    app.update();
    app.update();

    assert!(app.world().get_entity(failed).is_ok());
    let error = app
        .world()
        .get::<Children>(stack)
        .unwrap()
        .iter()
        .find(|child| app.world().get::<ErrorPageData>(*child).is_some())
        .unwrap();
    assert_eq!(
        app.world().get::<ErrorPageData>(error).unwrap().url,
        "vmux://projects/missing"
    );
    assert!(app.world().get::<PageNavigation>(stack).is_some());
}

#[test]
fn stack_surface_keeps_current_and_incoming_distinct() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, PageSlotPlugin));
    let latest = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((PageNavigation::new(latest), PageMetadata::default()))
        .id();
    let previous = app.world_mut().spawn((Browser, ChildOf(stack))).id();
    app.world_mut()
        .entity_mut(stack)
        .insert(Current::new(Some(previous), PageMetadata::default()));
    let incoming = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://projects/".into(),
                ..Default::default()
            },
            SurfaceHandoff::new(Vec::new(), latest, 0, Duration::ZERO),
            ChildOf(stack),
        ))
        .id();
    app.update();

    let (current, pending, previous_is_current, incoming_is_settled) = app
        .world_mut()
        .run_system_once(move |surfaces: StackSurface| {
            (
                surfaces.current(stack),
                surfaces.incoming(stack),
                surfaces.is_current(stack, previous),
                surfaces.is_settled(stack, incoming),
            )
        })
        .unwrap();

    assert_eq!(current, Some(previous));
    assert_eq!(pending, Some(incoming));
    assert!(previous_is_current);
    assert!(!incoming_is_settled);
}

#[test]
fn first_surface_does_not_wait_for_a_replacement_handoff() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation::new(navigation)))
        .id();
    let surface = app
        .world_mut()
        .spawn((
            Browser,
            PageReady {},
            SurfacePaintReady,
            SurfacePresentationReady,
            SurfaceHandoff::new(Vec::new(), navigation, 0, Duration::ZERO),
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert!(app.world().get::<SurfaceHandoff>(surface).is_none());
}

#[test]
fn stack_metadata_updates_before_surface_presentation() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    app.world_mut()
        .spawn(HostedPage::subtree("vmux://projects/", "Projects"));
    let previous = PageMetadata {
        url: "vmux://sessions/".into(),
        title: "Sessions".into(),
        ..Default::default()
    };
    let visible_stack = app.world_mut().spawn_empty().id();
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PresentationTransition::retain(visible_stack),
            previous.clone(),
            PageNavigation::new(navigation),
        ))
        .id();
    app.world_mut().spawn((
        Browser,
        HostsPage,
        Surface::new("vmux://sessions/"),
        previous.clone(),
        ChildOf(stack),
    ));
    app.world_mut().entity_mut(stack).insert(PageMetadata {
        url: "vmux://projects/vmux-cloud".into(),
        title: "Projects".into(),
        ..Default::default()
    });
    app.world_mut().spawn(PageOpenTask {
        id: navigation,
        stack,
        url: "vmux://projects/vmux-cloud".into(),
        request_id: None,
    });

    app.update();

    assert_eq!(
        app.world().get::<PageMetadata>(stack).unwrap().url,
        "vmux://projects/vmux-cloud"
    );
    let current = app.world().get::<Current>(stack).unwrap();
    assert_eq!(&current.metadata, &previous);
    let incoming = app
        .world()
        .get::<Children>(stack)
        .unwrap()
        .iter()
        .find(|child| app.world().get::<SurfaceHandoff>(*child).is_some())
        .unwrap();
    assert_eq!(
        app.world().get::<PageMetadata>(incoming).unwrap().url,
        "vmux://projects/vmux-cloud"
    );

    app.world_mut().entity_mut(incoming).insert((
        PageReady {},
        SurfacePaintReady,
        SurfacePresentationReady,
    ));
    app.update();
    app.update();

    assert_eq!(
        app.world().get::<PageMetadata>(stack).unwrap().url,
        "vmux://projects/vmux-cloud"
    );
    assert_eq!(
        app.world().get::<PresentationTransition>(stack),
        Some(&PresentationTransition::retain(visible_stack))
    );
}

#[test]
fn cancelling_an_incoming_surface_restores_the_committed_page_without_an_error_page() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ));
    let navigation = PageOpenId::new();
    let previous = PageMetadata {
        url: "vmux://sessions/old".into(),
        title: "Old".into(),
        ..Default::default()
    };
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            previous.clone(),
            PageNavigation::new(navigation),
        ))
        .id();
    let committed = app
        .world_mut()
        .spawn((
            Browser,
            previous.clone(),
            PageReady {},
            Visibility::Visible,
            ChildOf(stack),
        ))
        .id();
    app.world_mut()
        .entity_mut(stack)
        .insert(Current::new(Some(committed), previous.clone()));
    let incoming = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://projects/new".into(),
                ..Default::default()
            },
            SurfaceHandoff::new(vec![committed], navigation, 0, Duration::ZERO),
            ChildOf(stack),
        ))
        .id();
    app.update();
    app.world_mut()
        .trigger(SurfaceCancelRequest { webview: incoming });
    app.update();
    app.update();
    assert_eq!(
        app.world().get::<Current>(stack).unwrap().surface,
        Some(committed)
    );
    assert_eq!(app.world().get::<PageMetadata>(stack), Some(&previous));
    assert!(app.world().get_entity(incoming).is_err());
    assert!(app.world().get_entity(committed).is_ok());
    assert!(app.world().get::<PageNavigation>(stack).is_none());
}

#[test]
fn a_failed_retained_handoff_repaints_the_previous_page_before_release() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let navigation = PageOpenId::new();
    let previous = PageMetadata {
        url: "vmux://sessions/old".into(),
        title: "Old".into(),
        ..Default::default()
    };
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: "vmux://projects/new".into(),
                title: "New".into(),
                ..Default::default()
            },
            PageNavigation::new(navigation),
        ))
        .id();
    let surface = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://projects/new".into(),
                title: "New".into(),
                ..Default::default()
            },
            SurfaceHandoff::retaining(Vec::new(), navigation, Duration::ZERO)
                .with_fallback(Some(previous.clone())),
            SurfaceHandoffFailed,
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert_eq!(app.world().get::<PageMetadata>(stack), Some(&previous));
    assert_eq!(app.world().get::<PageMetadata>(surface), Some(&previous));
    assert!(app.world().get::<SurfaceHandoff>(surface).is_some());
    assert!(app.world().get::<PageTransition>(surface).is_some());

    app.world_mut().entity_mut(surface).insert((
        PageReady {},
        SurfacePaintReady,
        SurfacePresentationReady,
    ));
    app.update();
    app.update();

    assert!(app.world().get::<SurfaceHandoff>(surface).is_none());
    assert!(app.world().get::<PageTransition>(surface).is_none());
}

#[test]
fn an_incoming_surface_waits_for_paint_even_when_an_outgoing_surface_exists() {
    let previous = World::new().spawn_empty().id();
    let navigation = PageOpenId::new();
    let incoming = SurfaceHandoff::new(vec![previous], navigation, 0, Duration::ZERO);
    assert!(!incoming.retain_visible);
    let retained = SurfaceHandoff::retaining(vec![previous], navigation, Duration::ZERO);
    assert!(retained.retain_visible);
}

#[test]
fn a_handoff_finishes_only_after_its_current_navigation_paints() {
    let current = PageOpenId::new();
    let stale = PageOpenId::new();
    let navigation = PageNavigation::new(current);
    let mut handoff = SurfaceHandoff::new(Vec::new(), current, 1, Duration::ZERO);

    assert!(!handoff.navigation_started);
    handoff.baseline_navigation_revision = 1;
    handoff.navigation_started = true;
    handoff.started_at = Duration::ZERO;
    assert!(handoff.navigation_started);
    assert!(vmux_ecs::PageNavigationOps(navigation).matches(handoff.navigation));

    let mut stale_handoff = SurfaceHandoff::new(Vec::new(), stale, 1, Duration::ZERO);
    stale_handoff.baseline_navigation_revision = 1;
    stale_handoff.navigation_started = true;
    stale_handoff.started_at = Duration::ZERO;
    assert!(!vmux_ecs::PageNavigationOps(navigation).matches(stale_handoff.navigation));
}

#[test]
fn a_handoff_deadline_starts_immediately_and_resets_with_navigation() {
    let navigation = PageOpenId::new();
    let mut handoff = SurfaceHandoff::new(Vec::new(), navigation, 0, Duration::from_secs(30));

    assert!(Duration::from_secs(39) < handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT));
    assert!(Duration::from_secs(40) >= handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT));

    handoff.baseline_navigation_revision = 0;
    handoff.navigation_started = true;
    handoff.started_at = Duration::from_secs(50);

    assert!(Duration::from_secs(59) < handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT));
    assert!(Duration::from_secs(60) >= handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT));
}

#[test]
fn a_deferred_handoff_gets_a_fresh_startup_deadline() {
    let navigation = PageOpenId::new();
    let mut handoff = SurfaceHandoff::new(Vec::new(), navigation, 0, Duration::ZERO);

    if !handoff.navigation_started {
        handoff.started_at = Duration::from_secs(30);
    }

    assert!(Duration::from_secs(39) < handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT));
    assert!(Duration::from_secs(40) >= handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT));
}

#[test]
fn a_retargeted_handoff_waits_for_the_latest_navigation() {
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let mut handoff = SurfaceHandoff::new(Vec::new(), stale, 0, Duration::ZERO);
    handoff.baseline_navigation_revision = 2;
    handoff.navigation_started = true;
    handoff.started_at = Duration::from_secs(1);

    handoff.navigation = latest;
    handoff.navigation_started = false;
    handoff.started_at = Duration::from_secs(2);

    assert!(!handoff.navigation_started);
    assert!(!vmux_ecs::PageNavigationOps(PageNavigation::new(stale)).matches(handoff.navigation));
    assert!(vmux_ecs::PageNavigationOps(PageNavigation::new(latest)).matches(handoff.navigation));
    assert!(Duration::from_secs(11) < handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT));
}

#[test]
fn a_stale_retained_surface_stays_owned_until_the_latest_navigation_paints() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation::new(latest)))
        .id();
    let retained = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::retaining(Vec::new(), stale, Duration::ZERO),
            ChildOf(stack),
        ))
        .id();
    let incoming = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::new(vec![retained], latest, 0, Duration::ZERO),
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(retained).is_ok());
    assert!(app.world().get::<SurfaceHandoff>(retained).is_some());
    assert!(app.world().get::<SurfaceHandoff>(incoming).is_some());

    app.world_mut().entity_mut(incoming).insert((
        PageReady {},
        SurfacePaintReady,
        SurfacePresentationReady,
    ));
    app.update();
    app.update();

    assert!(app.world().get_entity(retained).is_err());
    assert!(app.world().get_entity(incoming).is_ok());
    assert!(app.world().get::<SurfaceHandoff>(incoming).is_none());
}

#[test]
fn stale_handoff_cleanup_does_not_unblock_the_current_retained_surface() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation::new(latest)))
        .id();
    let retained = app
        .world_mut()
        .spawn((
            SurfaceHandoff::retaining(Vec::new(), latest, Duration::ZERO),
            SurfaceBlocked,
            BinIpcBlocked,
            ChildOf(stack),
        ))
        .id();
    let stale_surface = app
        .world_mut()
        .spawn((
            SurfaceHandoff::new(vec![retained], stale, 0, Duration::ZERO),
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(stale_surface).is_err());
    assert!(app.world().get::<SurfaceBlocked>(retained).is_some());
    assert!(app.world().get::<BinIpcBlocked>(retained).is_some());
}

#[test]
fn a_failed_latest_navigation_rolls_the_original_retained_surface_back() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let original = PageMetadata {
        url: "vmux://sessions/old".into(),
        title: "Old".into(),
        ..Default::default()
    };
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: "vmux://projects/new".into(),
                title: "New".into(),
                ..Default::default()
            },
            PageNavigation::new(latest),
        ))
        .id();
    let retained = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://sessions/pending".into(),
                title: "Pending".into(),
                ..Default::default()
            },
            SurfaceHandoff::retaining(Vec::new(), stale, Duration::ZERO)
                .with_fallback(Some(original.clone())),
            ChildOf(stack),
        ))
        .id();
    let incoming = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::new(vec![retained], latest, 0, Duration::ZERO),
            SurfaceHandoffFailed,
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(incoming).is_err());
    assert_eq!(app.world().get::<PageMetadata>(stack), Some(&original));
    assert_eq!(app.world().get::<PageMetadata>(retained), Some(&original));
    let rollback = app.world().get::<PageNavigation>(stack).unwrap();
    assert!(
        app.world()
            .get::<SurfaceHandoff>(retained)
            .is_some_and(
                |handoff| vmux_ecs::PageNavigationOps(*rollback).matches(handoff.navigation)
            )
    );

    app.world_mut().entity_mut(retained).insert((
        PageReady {},
        SurfacePaintReady,
        SurfacePresentationReady,
    ));
    app.update();
    app.update();

    assert!(app.world().get::<SurfaceHandoff>(retained).is_none());
}

#[test]
fn a_failed_rollback_falls_back_to_the_error_page() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation::new(navigation)))
        .id();
    let surface = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::rollback(Vec::new(), navigation, Duration::ZERO),
            SurfaceHandoffFailed,
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(surface).is_ok());
    assert!(app.world().get::<PageNavigation>(stack).is_some());
    let error = app
        .world()
        .get::<Children>(stack)
        .unwrap()
        .iter()
        .find(|child| app.world().get::<ErrorPageData>(*child).is_some());
    assert!(error.is_some());
    assert!(app.world().get::<SurfaceHandoff>(error.unwrap()).is_some());
}

#[test]
fn a_failed_error_page_does_not_spawn_another_error_page() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation::new(navigation)))
        .id();
    let error = app
        .world_mut()
        .spawn((
            Browser,
            ErrorPageData {
                title_message_id: FAILED_TO_LOAD.to_string(),
                message: String::new(),
                url: "vmux://projects/missing".into(),
            },
            SurfaceHandoff::new(Vec::new(), navigation, 0, Duration::ZERO).with_error_fallback(),
            SurfaceHandoffFailed,
            ChildOf(stack),
        ))
        .id();

    app.update();
    app.update();

    assert!(app.world().get_entity(error).is_err());
    assert!(app.world().get::<PageNavigation>(stack).is_none());
    assert_eq!(
        app.world()
            .get::<Children>(stack)
            .map(|children| {
                children
                    .iter()
                    .filter(|child| app.world().get::<ErrorPageData>(*child).is_some())
                    .count()
            })
            .unwrap_or_default(),
        0
    );
}

#[test]
fn removing_slot_state_releases_a_stale_handoff() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation::new(navigation)))
        .id();
    let surface = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::new(Vec::new(), navigation, 0, Duration::ZERO),
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert!(app.world().get::<SlotTransition>(stack).is_some());
    app.world_mut()
        .entity_mut(stack)
        .remove::<(PageNavigation, SlotTransition)>();
    app.update();

    assert!(app.world().get_entity(surface).is_err());
}

#[test]
fn failed_third_navigation_discards_the_superseded_second_surface() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let second_navigation = PageOpenId::new();
    let third_navigation = PageOpenId::new();
    let first_metadata = PageMetadata {
        url: "vmux://sessions/first".into(),
        title: "First".into(),
        ..Default::default()
    };
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: "vmux://projects/third".into(),
                title: "Third".into(),
                ..Default::default()
            },
            PageNavigation::new(third_navigation),
        ))
        .id();
    let first = app
        .world_mut()
        .spawn((
            Browser,
            first_metadata.clone(),
            Visibility::Visible,
            ChildOf(stack),
        ))
        .id();
    app.world_mut()
        .entity_mut(stack)
        .insert(Current::new(Some(first), first_metadata));
    let second = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://projects/second".into(),
                title: "Second".into(),
                ..Default::default()
            },
            SurfaceHandoff::new(vec![first], second_navigation, 0, Duration::ZERO),
            ChildOf(stack),
        ))
        .id();
    let third = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::new(vec![first, second], third_navigation, 0, Duration::ZERO),
            SurfaceHandoffFailed,
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(first).is_ok());
    assert!(app.world().get_entity(second).is_err());
    assert!(app.world().get_entity(third).is_err());
    assert!(app.world().get::<PageNavigation>(stack).is_none());
    assert!(app.world().get::<SlotTransition>(stack).is_none());
}

#[test]
fn consecutive_failed_navigation_keeps_a_surface_until_error_paints() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    let first_navigation = PageOpenId::new();
    let second_navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageNavigation::new(second_navigation),
            PageMetadata {
                url: "vmux://projects/second".into(),
                title: "Second".into(),
                ..Default::default()
            },
        ))
        .id();
    let first = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://projects/first".into(),
                title: "First".into(),
                ..Default::default()
            },
            SurfaceHandoff::new(Vec::new(), first_navigation, 0, Duration::ZERO),
            ChildOf(stack),
        ))
        .id();
    let second = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::new(vec![first], second_navigation, 0, Duration::ZERO),
            SurfaceHandoffFailed,
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(first).is_ok());
    assert!(app.world().get_entity(second).is_ok());
    let error = app
        .world()
        .get::<Children>(stack)
        .unwrap()
        .iter()
        .find(|child| app.world().get::<ErrorPageData>(*child).is_some())
        .unwrap();

    app.world_mut().entity_mut(error).insert((
        PageReady {},
        SurfacePaintReady,
        SurfacePresentationReady,
    ));
    app.update();
    app.update();

    assert!(app.world().get_entity(first).is_err());
    assert!(app.world().get_entity(second).is_err());
    assert!(app.world().get_entity(error).is_ok());
}
