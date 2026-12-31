use std::time::Duration;
use vmux_ecs::time::TimePlugin;

use bevy_ecs::schedule::ApplyDeferred;
use vmux_ecs::PageOpenId;

use super::state::AckKind;
use super::*;
use crate::stack::StackBundle;

#[test]
fn settled_surface_metadata_updates_the_visible_stack_without_navigation() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TimePlugin,
        PageSlotPlugin,
    ));
    let metadata = PageMetadata {
        url: "git://repository".to_string(),
        ..Default::default()
    };
    let stack = app.world_mut().spawn(StackBundle::default()).id();
    app.world_mut().entity_mut(stack).insert(metadata.clone());
    let surface = app
        .world_mut()
        .spawn((Browser, metadata.clone(), ChildOf(stack)))
        .id();
    app.world_mut().entity_mut(stack).insert(Current {
        surface: Some(surface),
        metadata,
    });
    app.update();
    app.world_mut()
        .get_mut::<PageMetadata>(surface)
        .unwrap()
        .url = "git://repository#diff-file".to_string();
    app.update();
    assert_eq!(
        app.world().get::<PageMetadata>(stack).unwrap().url,
        "git://repository#diff-file"
    );
    let current = app.world().get::<Current>(stack).unwrap();
    assert_eq!(current.surface, Some(surface));
    assert_eq!(current.metadata.url, "git://repository#diff-file");
    assert!(app.world().get::<Transition>(stack).is_none());
}

#[test]
fn prepare_captures_the_live_surface_metadata() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TimePlugin,
        PageSlotPlugin,
    ));
    let request = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), PageNavigation(request)))
        .id();
    let current = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "https://current.example/".into(),
                ..Default::default()
            },
            ChildOf(stack),
        ))
        .id();
    app.world_mut().entity_mut(stack).insert((
        Current {
            surface: Some(current),
            metadata: PageMetadata {
                url: "https://stale.example/".into(),
                ..Default::default()
            },
        },
        PageMetadata {
            url: "vmux://incoming/".into(),
            ..Default::default()
        },
    ));
    app.world_mut().spawn((
        Browser,
        PageMetadata {
            url: "vmux://incoming/".into(),
            ..Default::default()
        },
        SurfaceHandoff::from((vec![current], request, 0, Duration::ZERO)),
        ChildOf(stack),
    ));

    app.update();

    assert_eq!(
        app.world().get::<Current>(stack).unwrap().metadata.url,
        "https://current.example/"
    );
}

#[test]
fn prepare_seeds_readiness_already_held_by_a_reused_surface() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TimePlugin,
        PageSlotPlugin,
    ));
    let request = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), PageNavigation(request)))
        .id();
    let incoming = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://sessions/".into(),
                ..Default::default()
            },
            PageReady {},
            SurfacePaintReady,
            SurfacePresentationReady,
            SurfaceHandoff::from((Vec::new(), request, 0, Duration::ZERO)),
            ChildOf(stack),
        ))
        .id();

    app.update();

    let transition = app.world().get::<Transition>(stack).unwrap();
    assert_eq!(transition.incoming, incoming);
    assert_eq!(transition.phase, Phase::Committed);
}

#[test]
fn prepare_prefers_failure_over_success_markers() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TimePlugin,
        PageSlotPlugin,
    ));
    let request = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), PageNavigation(request)))
        .id();
    app.world_mut().spawn((
        Browser,
        PageMetadata {
            url: "vmux://sessions/".into(),
            ..Default::default()
        },
        PageReady {},
        SurfacePaintReady,
        SurfacePresentationReady,
        SurfaceHandoffFailed,
        SurfaceHandoff::from((Vec::new(), request, 0, Duration::ZERO)),
        ChildOf(stack),
    ));

    app.update();

    assert_eq!(
        app.world().get::<Transition>(stack).unwrap().phase,
        Phase::Failed
    );
}

#[test]
fn prepare_keeps_a_deadline_before_navigation_starts() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TimePlugin,
        PageSlotPlugin,
    ));
    let request = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), PageNavigation(request)))
        .id();
    let incoming = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://sessions/".into(),
                ..Default::default()
            },
            SurfaceHandoff::from((Vec::new(), request, 0, Duration::ZERO)),
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert!(
        app.world()
            .get::<Transition>(stack)
            .is_some_and(|transition| transition.deadline.is_some())
    );

    {
        let mut handoff = app.world_mut().get_mut::<SurfaceHandoff>(incoming).unwrap();
        handoff.baseline_navigation_revision = 1;
        handoff.navigation_started = true;
        handoff.started_at = Duration::ZERO;
    }
    app.update();

    assert!(
        app.world()
            .get::<Transition>(stack)
            .is_some_and(|transition| transition.deadline.is_some())
    );
}

#[test]
fn hosted_surface_waits_for_native_presentation_settle() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TimePlugin,
        PageSlotPlugin,
    ));
    let request = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), PageNavigation(request)))
        .id();
    app.world_mut().spawn((
        Browser,
        HostsPage,
        PageMetadata {
            url: "vmux://sessions/".into(),
            ..Default::default()
        },
        PageReady {},
        SurfacePaintReady,
        PagePresented,
        SurfaceHandoff::from((Vec::new(), request, 0, Duration::ZERO)),
        ChildOf(stack),
    ));

    app.update();

    assert_eq!(
        app.world().get::<Transition>(stack).unwrap().phase,
        Phase::Painted
    );
}

#[test]
fn a_ready_page_commits_in_the_same_frame() {
    let incoming = Entity::from_bits(2);
    let mut transition = Transition::from((PageOpenId::new(), incoming, Duration::MAX));

    for kind in [AckKind::Loaded, AckKind::Painted, AckKind::Presented] {
        let _ = ReadinessAdvance::from((
            &mut transition.readiness,
            &mut transition.phase,
            &mut transition.deadline,
            kind,
        ));
    }

    assert_eq!(transition.phase, Phase::Committed);
}

#[test]
fn committed_transition_ignores_a_late_failure() {
    let incoming = Entity::from_bits(2);
    let mut transition = Transition::from((PageOpenId::new(), incoming, Duration::MAX));

    for kind in [
        AckKind::Loaded,
        AckKind::Painted,
        AckKind::Presented,
        AckKind::Failed,
    ] {
        let _ = ReadinessAdvance::from((
            &mut transition.readiness,
            &mut transition.phase,
            &mut transition.deadline,
            kind,
        ));
    }

    assert_eq!(transition.phase, Phase::Committed);
}

#[test]
fn failed_transition_never_commits() {
    let incoming = Entity::from_bits(2);
    let mut transition = Transition::from((PageOpenId::new(), incoming, Duration::MAX));

    for kind in [AckKind::Loaded, AckKind::Failed] {
        let _ = ReadinessAdvance::from((
            &mut transition.readiness,
            &mut transition.phase,
            &mut transition.deadline,
            kind,
        ));
    }

    assert_eq!(transition.phase, Phase::Failed);
}

#[test]
fn first_surface_survives_a_slow_renderer_start() {
    let mut app = App::new();
    app.add_systems(Update, expire);
    let incoming = app.world_mut().spawn_empty().id();
    let stack = app
        .world_mut()
        .spawn((
            Current::default(),
            Transition::from((PageOpenId::new(), incoming, Duration::ZERO)),
        ))
        .id();

    app.update();

    let transition = app.world().get::<Transition>(stack).unwrap();
    assert_eq!(transition.phase, Phase::Loading);
    assert!(transition.deadline.is_none());
}

#[test]
fn first_surface_commits_when_the_renderer_becomes_ready_after_timeout() {
    let mut app = App::new();
    app.add_systems(Update, expire);
    let incoming = app.world_mut().spawn_empty().id();
    let stack = app
        .world_mut()
        .spawn((
            Current::default(),
            Transition::from((PageOpenId::new(), incoming, Duration::ZERO)),
        ))
        .id();

    app.update();
    let mut transition = app.world_mut().get_mut::<Transition>(stack).unwrap();
    let transition = &mut *transition;
    for kind in [AckKind::Loaded, AckKind::Painted, AckKind::Presented] {
        let _ = ReadinessAdvance::from((
            &mut transition.readiness,
            &mut transition.phase,
            &mut transition.deadline,
            kind,
        ));
    }

    assert_eq!(transition.phase, Phase::Committed);
}

#[test]
fn replacement_surface_still_fails_after_its_deadline() {
    let mut app = App::new();
    app.add_systems(Update, expire);
    let current = app.world_mut().spawn_empty().id();
    let incoming = app.world_mut().spawn_empty().id();
    let stack = app
        .world_mut()
        .spawn((
            Current {
                surface: Some(current),
                metadata: PageMetadata::default(),
            },
            Transition::from((PageOpenId::new(), incoming, Duration::ZERO)),
        ))
        .id();

    app.update();

    assert_eq!(
        app.world().get::<Transition>(stack).unwrap().phase,
        Phase::Failed
    );
}

#[test]
fn stable_slot_forgets_a_surface_removed_by_legacy_code() {
    let mut app = App::new();
    app.add_systems(Update, reconcile);
    let removed = app.world_mut().spawn(Browser).id();
    let stack = app
        .world_mut()
        .spawn(Current {
            surface: Some(removed),
            metadata: PageMetadata::default(),
        })
        .id();
    app.world_mut().entity_mut(removed).despawn();

    app.update();

    assert_eq!(app.world().get::<Current>(stack).unwrap().surface, None);
}

#[test]
fn removed_incoming_surface_rolls_the_stack_back() {
    let mut app = App::new();
    app.add_systems(Update, reconcile);
    let previous = app
        .world_mut()
        .spawn((Browser, SurfaceBlocked, BinIpcBlocked))
        .id();
    let incoming = app.world_mut().spawn(Browser).id();
    let request = PageOpenId::new();
    let mut transition = Transition::from((request, incoming, Duration::MAX));
    transition.previous.push(previous);
    let stack = app
        .world_mut()
        .spawn((
            Current {
                surface: Some(previous),
                metadata: PageMetadata::default(),
            },
            PageNavigation(request),
            transition,
        ))
        .id();
    app.world_mut().entity_mut(incoming).despawn();

    app.update();

    assert!(app.world().get::<Transition>(stack).is_none());
    assert!(app.world().get::<PageNavigation>(stack).is_none());
    assert!(
        app.world()
            .get::<SurfaceInteractionRestore>(previous)
            .is_some()
    );
    assert!(app.world().get::<SurfaceBlocked>(previous).is_none());
}

#[test]
fn removed_superseded_surface_cannot_rollback_the_latest_navigation() {
    let mut app = App::new();
    app.add_systems(
        Update,
        (reconcile, ApplyDeferred, discard_superseded, ApplyDeferred).chain(),
    );
    let previous = app
        .world_mut()
        .spawn((Browser, SurfaceBlocked, BinIpcBlocked))
        .id();
    let incoming = app.world_mut().spawn(Browser).id();
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let mut transition = Transition::from((stale, incoming, Duration::MAX));
    transition.previous.push(previous);
    let stack = app
        .world_mut()
        .spawn((
            Current {
                surface: Some(previous),
                metadata: PageMetadata::default(),
            },
            PageNavigation(latest),
            transition,
        ))
        .id();
    app.world_mut().entity_mut(incoming).despawn();

    app.update();

    assert!(app.world().get::<Transition>(stack).is_none());
    assert!(
        app.world()
            .get::<PageNavigation>(stack)
            .is_some_and(|navigation| navigation.0 == latest)
    );
    assert!(app.world().get::<SurfaceBlocked>(previous).is_some());
    assert!(
        app.world()
            .get::<SurfaceInteractionRestore>(previous)
            .is_none()
    );
}

#[test]
fn stale_ack_cannot_advance_a_superseded_navigation() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<Ack>()
        .add_systems(Update, apply);
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation(latest)).id();
    let surface = app.world_mut().spawn(ChildOf(stack)).id();
    app.world_mut()
        .entity_mut(stack)
        .insert(Transition::from((stale, surface, Duration::MAX)));
    app.world_mut().resource_mut::<Messages<Ack>>().write(Ack {
        surface,
        request: stale,
        kind: AckKind::Loaded,
    });

    app.update();

    assert_eq!(
        app.world().get::<Transition>(stack).unwrap().phase,
        Phase::Loading
    );
}

#[test]
fn ack_without_navigation_cannot_advance_a_transition() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<Ack>()
        .add_systems(Update, apply);
    let request = PageOpenId::new();
    let stack = app.world_mut().spawn_empty().id();
    let surface = app.world_mut().spawn(ChildOf(stack)).id();
    app.world_mut()
        .entity_mut(stack)
        .insert(Transition::from((request, surface, Duration::MAX)));
    app.world_mut().resource_mut::<Messages<Ack>>().write(Ack {
        surface,
        request,
        kind: AckKind::Loaded,
    });

    app.update();

    assert_eq!(
        app.world().get::<Transition>(stack).unwrap().phase,
        Phase::Loading
    );
}

#[test]
fn navigation_change_discards_a_superseded_transition() {
    let mut app = App::new();
    app.add_systems(Update, (discard_superseded, ApplyDeferred).chain());
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let surface = app.world_mut().spawn(Browser).id();
    let stack = app
        .world_mut()
        .spawn((
            PageNavigation(latest),
            Transition::from((stale, surface, Duration::MAX)),
        ))
        .id();

    app.update();

    assert!(app.world().get::<Transition>(stack).is_none());
}
