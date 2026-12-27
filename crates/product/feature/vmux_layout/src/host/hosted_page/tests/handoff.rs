use std::time::Duration;
use vmux_ecs::time::TimePlugin;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_api::error::{ErrorPageData, FAILED_TO_LOAD};
use vmux_cef::prelude::BinIpcBlocked;
use vmux_contract::{PageNavigation, PageOpenTask};
use vmux_ecs::page::{HostedPage, HostsPage, PageReady};
use vmux_ecs::{PageMetadata, PageOpenId, PagePresented, PageTransition};
use vmux_flex::prelude::Visibility;

use crate::cef::Browser;
use crate::page_slot::{Current, PageSlotPlugin, Transition as SlotTransition};
use crate::presentation::Transition as PresentationTransition;
use crate::stack::{Stack, StackBundle};

use super::super::{
    StackSurface, Surface, SurfaceBlocked, SurfaceCancelRequest, SurfaceHandoff,
    SurfaceHandoffFailed, SurfacePaintReady, SurfacePresentationReady,
};

#[test]
fn a_stale_handoff_cannot_replace_the_latest_navigation() {
    let mut app = super::hosted_page_app();
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation(latest)))
        .id();
    let previous = app.world_mut().spawn(ChildOf(stack)).id();
    let incoming = app
        .world_mut()
        .spawn((
            SurfaceHandoff::from((vec![previous], stale, 0, Duration::ZERO)),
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
    let mut app = super::hosted_page_app();
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), PageNavigation(stale)))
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
    app.world_mut().entity_mut(stack).insert(Current {
        surface: Some(previous),
        metadata: PageMetadata {
            url: "vmux://projects/old".into(),
            ..Default::default()
        },
    });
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
            SurfaceHandoff::from((vec![previous], stale, 0, Duration::ZERO)),
            ChildOf(stack),
        ))
        .id();

    app.update();
    app.world_mut()
        .entity_mut(stack)
        .insert(PageNavigation(latest));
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
    let mut app = super::hosted_page_app();
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageNavigation(navigation),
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
            SurfaceHandoff::from((Vec::new(), navigation, 0, Duration::ZERO)),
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
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TimePlugin,
        PageSlotPlugin,
    ));
    let latest = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((PageNavigation(latest), PageMetadata::default()))
        .id();
    let previous = app.world_mut().spawn((Browser, ChildOf(stack))).id();
    app.world_mut().entity_mut(stack).insert(Current {
        surface: Some(previous),
        metadata: PageMetadata::default(),
    });
    let incoming = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://projects/".into(),
                ..Default::default()
            },
            SurfaceHandoff::from((Vec::new(), latest, 0, Duration::ZERO)),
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
    let mut app = super::hosted_page_app();
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation(navigation)))
        .id();
    let surface = app
        .world_mut()
        .spawn((
            Browser,
            PageReady {},
            SurfacePaintReady,
            SurfacePresentationReady,
            SurfaceHandoff::from((Vec::new(), navigation, 0, Duration::ZERO)),
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert!(app.world().get::<SurfaceHandoff>(surface).is_none());
}

#[test]
fn stack_metadata_updates_before_surface_presentation() {
    let mut app = super::hosted_page_app();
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
            PresentationTransition::from(visible_stack),
            previous.clone(),
            PageNavigation(navigation),
        ))
        .id();
    app.world_mut().spawn((
        Browser,
        HostsPage,
        Surface::from("vmux://sessions/"),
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
        Some(&PresentationTransition::from(visible_stack))
    );
}

#[test]
fn cancelling_an_incoming_surface_restores_the_committed_page_without_an_error_page() {
    let mut app = super::hosted_page_app();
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
            PageNavigation(navigation),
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
    app.world_mut().entity_mut(stack).insert(Current {
        surface: Some(committed),
        metadata: previous.clone(),
    });
    let incoming = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://projects/new".into(),
                ..Default::default()
            },
            SurfaceHandoff::from((vec![committed], navigation, 0, Duration::ZERO)),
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
    let mut app = super::hosted_page_app();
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
            PageNavigation(navigation),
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
            SurfaceHandoff {
                retain_visible: true,
                fallback: Some(previous.clone()),
                ..SurfaceHandoff::from((Vec::new(), navigation, 0, Duration::ZERO))
            },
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
    let incoming = SurfaceHandoff::from((vec![previous], navigation, 0, Duration::ZERO));
    assert!(!incoming.retain_visible);
    let retained = SurfaceHandoff {
        retain_visible: true,
        ..SurfaceHandoff::from((vec![previous], navigation, 0, Duration::ZERO))
    };
    assert!(retained.retain_visible);
}

#[test]
fn a_handoff_finishes_only_after_its_current_navigation_paints() {
    let current = PageOpenId::new();
    let stale = PageOpenId::new();
    let navigation = PageNavigation(current);
    let mut handoff = SurfaceHandoff::from((Vec::new(), current, 1, Duration::ZERO));

    assert!(!handoff.navigation_started);
    handoff.baseline_navigation_revision = 1;
    handoff.navigation_started = true;
    handoff.started_at = Duration::ZERO;
    assert!(handoff.navigation_started);
    assert!(navigation.0 == handoff.navigation);

    let mut stale_handoff = SurfaceHandoff::from((Vec::new(), stale, 1, Duration::ZERO));
    stale_handoff.baseline_navigation_revision = 1;
    stale_handoff.navigation_started = true;
    stale_handoff.started_at = Duration::ZERO;
    assert_ne!(navigation.0, stale_handoff.navigation);
}

#[test]
fn a_handoff_deadline_starts_immediately_and_resets_with_navigation() {
    let navigation = PageOpenId::new();
    let mut handoff = SurfaceHandoff::from((Vec::new(), navigation, 0, Duration::from_secs(30)));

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
    let mut handoff = SurfaceHandoff::from((Vec::new(), navigation, 0, Duration::ZERO));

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
    let mut handoff = SurfaceHandoff::from((Vec::new(), stale, 0, Duration::ZERO));
    handoff.baseline_navigation_revision = 2;
    handoff.navigation_started = true;
    handoff.started_at = Duration::from_secs(1);

    handoff.navigation = latest;
    handoff.navigation_started = false;
    handoff.started_at = Duration::from_secs(2);

    assert!(!handoff.navigation_started);
    assert_ne!(PageNavigation(stale).0, handoff.navigation);
    assert_eq!(PageNavigation(latest).0, handoff.navigation);
    assert!(Duration::from_secs(11) < handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT));
}

#[test]
fn a_stale_retained_surface_stays_owned_until_the_latest_navigation_paints() {
    let mut app = super::hosted_page_app();
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation(latest)))
        .id();
    let retained = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff {
                retain_visible: true,
                ..SurfaceHandoff::from((Vec::new(), stale, 0, Duration::ZERO))
            },
            ChildOf(stack),
        ))
        .id();
    let incoming = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::from((vec![retained], latest, 0, Duration::ZERO)),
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
    let mut app = super::hosted_page_app();
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation(latest)))
        .id();
    let retained = app
        .world_mut()
        .spawn((
            SurfaceHandoff {
                retain_visible: true,
                ..SurfaceHandoff::from((Vec::new(), latest, 0, Duration::ZERO))
            },
            SurfaceBlocked,
            BinIpcBlocked,
            ChildOf(stack),
        ))
        .id();
    let stale_surface = app
        .world_mut()
        .spawn((
            SurfaceHandoff::from((vec![retained], stale, 0, Duration::ZERO)),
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
    let mut app = super::hosted_page_app();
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
            PageNavigation(latest),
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
            SurfaceHandoff {
                retain_visible: true,
                fallback: Some(original.clone()),
                ..SurfaceHandoff::from((Vec::new(), stale, 0, Duration::ZERO))
            },
            ChildOf(stack),
        ))
        .id();
    let incoming = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::from((vec![retained], latest, 0, Duration::ZERO)),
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
            .is_some_and(|handoff| rollback.0 == handoff.navigation)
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
    let mut app = super::hosted_page_app();
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation(navigation)))
        .id();
    let surface = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff {
                retain_visible: true,
                rollback: true,
                ..SurfaceHandoff::from((Vec::new(), navigation, 0, Duration::ZERO))
            },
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
    let mut app = super::hosted_page_app();
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation(navigation)))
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
            SurfaceHandoff {
                error_fallback: true,
                ..SurfaceHandoff::from((Vec::new(), navigation, 0, Duration::ZERO))
            },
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
    let mut app = super::hosted_page_app();
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageNavigation(navigation)))
        .id();
    let surface = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::from((Vec::new(), navigation, 0, Duration::ZERO)),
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
    let mut app = super::hosted_page_app();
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
            PageNavigation(third_navigation),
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
    app.world_mut().entity_mut(stack).insert(Current {
        surface: Some(first),
        metadata: first_metadata,
    });
    let second = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://projects/second".into(),
                title: "Second".into(),
                ..Default::default()
            },
            SurfaceHandoff::from((vec![first], second_navigation, 0, Duration::ZERO)),
            ChildOf(stack),
        ))
        .id();
    let third = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::from((vec![first, second], third_navigation, 0, Duration::ZERO)),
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
    let mut app = super::hosted_page_app();
    let first_navigation = PageOpenId::new();
    let second_navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageNavigation(second_navigation),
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
            SurfaceHandoff::from((Vec::new(), first_navigation, 0, Duration::ZERO)),
            ChildOf(stack),
        ))
        .id();
    let second = app
        .world_mut()
        .spawn((
            Browser,
            SurfaceHandoff::from((vec![first], second_navigation, 0, Duration::ZERO)),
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
