use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use bevy_time::prelude::*;
use bevy_time::{TimeUpdateStrategy, Virtual};
use vmux_cef::prelude::HostWindow;
use vmux_contract::{PageNavigation, PageOpenHandled, PageOpenTask};
use vmux_ecs::page::{HostsPage, PageReady, PrewarmPage};
use vmux_ecs::{PageOpenId, PageOpenSet};

use crate::cef::{Browser, LayoutCef};
use crate::hosted_page::SurfaceHandoffFailed;
use crate::window::VmuxWindow;

use super::super::pool::WarmPagePoolNode;
use super::super::{PrewarmPagesPlugin, RendererPool, WarmPageSpare};

struct PoolFixture {
    app: App,
    registration: Entity,
}

impl PoolFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            PrewarmPagesPlugin,
        ))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        app.world_mut()
            .resource_mut::<Time<Virtual>>()
            .set_max_delta(Duration::from_secs(10));
        let window = app.world_mut().spawn_empty().id();
        app.world_mut().spawn((VmuxWindow, HostWindow(window)));
        app.world_mut().spawn((LayoutCef, PageReady {}));
        let registration = app
            .world_mut()
            .spawn(PrewarmPage::host("git", "git://", "Git", 1))
            .id();
        app.update();
        app.update();
        Self { app, registration }
    }

    fn spare(&mut self) -> Option<Entity> {
        self.app
            .world_mut()
            .query_filtered::<Entity, With<WarmPageSpare>>()
            .iter(self.app.world())
            .next()
    }

    fn fail(&mut self) {
        let spare = self.spare().expect("pool produced no spare");
        self.app
            .world_mut()
            .entity_mut(spare)
            .insert(SurfaceHandoffFailed);
        self.advance(0);
        assert!(self.app.world().get_entity(spare).is_err());
    }

    fn advance(&mut self, milliseconds: u64) {
        self.app
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                milliseconds,
            )));
        self.app.update();
    }

    fn register_again(&mut self) {
        self.app.world_mut().despawn(self.registration);
        self.advance(0);
        self.registration = self
            .app
            .world_mut()
            .spawn(PrewarmPage::host("git", "git://", "Git", 1))
            .id();
        self.advance(0);
    }
}

#[test]
fn registered_pools_fill_for_every_page() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_plugins(PrewarmPagesPlugin);
    let window = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((VmuxWindow, HostWindow(window)));
    app.world_mut().spawn((LayoutCef, PageReady {}));
    for (host, title) in [("history", "History"), ("lsp", "Language Servers")] {
        app.world_mut().spawn(PrewarmPage::host(
            host,
            if host == "history" {
                "vmux://history/"
            } else {
                "vmux://lsp/"
            },
            title,
            1,
        ));
    }

    app.update();
    app.update();

    assert_eq!(
        app.world_mut()
            .query_filtered::<(), (With<WarmPageSpare>, With<HostsPage>)>()
            .iter(app.world())
            .count(),
        2
    );
}

#[test]
fn registered_pool_removes_excess_and_unregistered_spares() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_plugins(PrewarmPagesPlugin);
    let window = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((VmuxWindow, HostWindow(window)));
    app.world_mut().spawn((LayoutCef, PageReady {}));
    let page = app
        .world_mut()
        .spawn(PrewarmPage::host(
            "projects",
            "vmux://projects/",
            "Projects",
            2,
        ))
        .id();

    app.update();
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&WarmPageSpare>()
            .iter(app.world())
            .count(),
        2
    );

    app.world_mut().entity_mut(page).insert(PrewarmPage::host(
        "projects",
        "vmux://projects/",
        "Projects",
        1,
    ));
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&WarmPageSpare>()
            .iter(app.world())
            .count(),
        1
    );

    app.world_mut().entity_mut(page).despawn();
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&WarmPageSpare>()
            .iter(app.world())
            .count(),
        0
    );
    assert_eq!(
        app.world_mut()
            .query::<&WarmPagePoolNode>()
            .iter(app.world())
            .count(),
        0
    );
}

#[test]
fn failed_spare_is_removed_before_replacement() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_plugins(PrewarmPagesPlugin);
    let window = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((VmuxWindow, HostWindow(window)));
    app.world_mut().spawn((LayoutCef, PageReady {}));
    app.world_mut()
        .spawn(PrewarmPage::host("git", "git://", "Git", 1));

    app.update();
    app.update();
    let spare = app
        .world_mut()
        .query_filtered::<Entity, With<WarmPageSpare>>()
        .single(app.world())
        .unwrap();
    app.world_mut()
        .entity_mut(spare)
        .insert(SurfaceHandoffFailed);

    app.update();

    assert!(app.world().get_entity(spare).is_err());
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<WarmPageSpare>>()
            .iter(app.world())
            .count(),
        0
    );
}

#[test]
fn ready_spare_does_not_cancel_a_sibling_failure_backoff() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_plugins(PrewarmPagesPlugin);
    let window = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((VmuxWindow, HostWindow(window)));
    app.world_mut().spawn((LayoutCef, PageReady {}));
    app.world_mut()
        .spawn(PrewarmPage::host("git", "git://", "Git", 2));
    let ready = app
        .world_mut()
        .spawn((Browser, WarmPageSpare { url: "git://" }, PageReady {}))
        .id();
    let failed = app
        .world_mut()
        .spawn((
            Browser,
            WarmPageSpare { url: "git://" },
            SurfaceHandoffFailed,
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(ready).is_ok());
    assert!(app.world().get_entity(failed).is_err());
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<WarmPageSpare>>()
            .iter(app.world())
            .count(),
        1
    );
}

#[test]
fn pool_replacement_obeys_exponential_backoff_and_caps_the_delay() {
    let mut fixture = PoolFixture::new();
    for delay in [100, 200, 400, 800, 1600, 1600] {
        fixture.fail();
        assert!(fixture.spare().is_none());
        fixture.advance(delay - 1);
        assert!(fixture.spare().is_none());
        fixture.advance(1);
        assert!(fixture.spare().is_some());
    }
}

#[test]
fn recreating_a_pool_drops_its_previous_retry_state() {
    let mut fixture = PoolFixture::new();
    fixture.fail();
    fixture.advance(100);
    fixture.fail();
    fixture.register_again();
    assert!(fixture.spare().is_some());
    fixture.fail();
    fixture.advance(99);
    assert!(fixture.spare().is_none());
    fixture.advance(1);
    assert!(fixture.spare().is_some());
}

#[test]
fn a_stale_request_cannot_reserve_a_ready_renderer() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        PrewarmPagesPlugin,
    ));
    let current = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation(current)).id();
    let stale = app
        .world_mut()
        .spawn(PageOpenTask {
            id: PageOpenId::new(),
            stack,
            url: "file://".into(),
            request_id: None,
        })
        .id();
    let valid = app
        .world_mut()
        .spawn(PageOpenTask {
            id: current,
            stack,
            url: "file://".into(),
            request_id: None,
        })
        .id();
    let spare = app
        .world_mut()
        .spawn((WarmPageSpare { url: "file://" }, PageReady {}))
        .id();
    let claims = app
        .world_mut()
        .run_system_once(move |mut pool: RendererPool| {
            [pool.take("file://", stale), pool.take("file://", valid)]
        })
        .unwrap();
    assert_eq!(claims, [None, Some(spare)]);
}

#[test]
fn registered_open_keeps_another_windows_ready_spare() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        PrewarmPagesPlugin,
    ));
    app.world_mut().spawn(PrewarmPage::host(
        "history",
        "vmux://history/",
        "History",
        1,
    ));
    let a = app.world_mut().spawn_empty().id();
    let b = app.world_mut().spawn_empty().id();
    let root_a = app
        .world_mut()
        .spawn((HostWindow(a), crate::window::WindowHost(a)))
        .id();
    let root_b = app
        .world_mut()
        .spawn((HostWindow(b), crate::window::WindowHost(b)))
        .id();
    let id = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((PageNavigation(id), ChildOf(root_a)))
        .id();
    let foreign = app
        .world_mut()
        .spawn((
            WarmPageSpare {
                url: "vmux://history/",
            },
            PageReady {},
            ChildOf(root_b),
        ))
        .id();
    let task = app
        .world_mut()
        .spawn(PageOpenTask {
            id,
            stack,
            url: "vmux://history/recent".into(),
            request_id: None,
        })
        .id();
    app.update();
    assert!(app.world().get::<PageOpenHandled>(task).is_some());
    assert_eq!(
        app.world().get::<ChildOf>(foreign).unwrap().parent(),
        root_b
    );
    assert!(app.world().get::<WarmPageSpare>(foreign).is_some());
    let children = app.world().get::<Children>(stack).unwrap();
    assert!(!children.contains(&foreign));
    assert_eq!(children.len(), 1);
}

#[test]
fn removing_an_empty_retry_pool_replenishes_in_the_remaining_window() {
    let mut fixture = PoolFixture::new();
    let b = fixture.app.world_mut().spawn_empty().id();
    let root_b = fixture
        .app
        .world_mut()
        .spawn((VmuxWindow, HostWindow(b), crate::window::WindowHost(b)))
        .id();
    fixture.advance(0);
    fixture.fail();
    let pool = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<WarmPagePoolNode>>()
        .single(fixture.app.world())
        .unwrap();
    let root_a = fixture.app.world().get::<ChildOf>(pool).unwrap().parent();
    fixture.app.world_mut().despawn(root_a);
    fixture.advance(0);
    let replacement = fixture
        .spare()
        .expect("remaining window received no replacement renderer");
    let new_pool = fixture
        .app
        .world()
        .get::<ChildOf>(replacement)
        .unwrap()
        .parent();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ChildOf>(new_pool)
            .unwrap()
            .parent(),
        root_b
    );
    fixture.fail();
    fixture.advance(99);
    assert!(fixture.spare().is_none());
    fixture.advance(1);
    assert!(fixture.spare().is_some());
}

#[test]
fn shrinking_capacity_does_not_evict_a_renderer_claimed_in_the_same_frame() {
    let mut fixture = PoolFixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.registration)
        .insert(PrewarmPage::renderer("git://", "Git", 2));
    fixture.advance(0);
    let spares = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<WarmPageSpare>>()
        .iter(fixture.app.world())
        .collect::<Vec<_>>();
    assert_eq!(spares.len(), 2);
    let ready = spares[1];
    let pool = fixture.app.world().get::<ChildOf>(ready).unwrap().parent();
    let root = fixture.app.world().get::<ChildOf>(pool).unwrap().parent();
    fixture
        .app
        .world_mut()
        .entity_mut(ready)
        .insert(PageReady {});
    let id = PageOpenId::new();
    let stack = fixture
        .app
        .world_mut()
        .spawn((PageNavigation(id), ChildOf(root)))
        .id();
    let request = fixture
        .app
        .world_mut()
        .spawn(PageOpenTask {
            id,
            stack,
            url: "git://".into(),
            request_id: None,
        })
        .id();
    fixture.app.add_systems(
        Update,
        (move |mut pool: RendererPool, mut commands: Commands| {
            if let Some(renderer) = pool.take("git://", request) {
                commands.entity(renderer).insert(ChildOf(stack));
            }
        })
        .in_set(PageOpenSet::HandleKnownPages),
    );
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.registration)
        .insert(PrewarmPage::renderer("git://", "Git", 1));
    fixture.advance(0);
    assert!(fixture.app.world().get_entity(ready).is_ok());
    assert_eq!(
        fixture.app.world().get::<ChildOf>(ready).unwrap().parent(),
        stack
    );
    assert!(fixture.app.world().get::<WarmPageSpare>(ready).is_none());
}

#[test]
fn retry_backoff_above_250ms_advances_under_default_virtual_time_clamp() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        PrewarmPagesPlugin,
    ))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    let window = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((VmuxWindow, HostWindow(window)));
    app.world_mut().spawn((LayoutCef, PageReady {}));
    app.world_mut()
        .spawn(PrewarmPage::host("git", "git://", "Git", 1));
    app.update();
    app.update();

    for delay in [100_u64, 200, 400] {
        let spare = app
            .world_mut()
            .query_filtered::<Entity, With<WarmPageSpare>>()
            .iter(app.world())
            .next()
            .expect("pool produced no spare");
        app.world_mut()
            .entity_mut(spare)
            .insert(SurfaceHandoffFailed);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        app.update();
        assert!(app.world().get_entity(spare).is_err());

        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            delay,
        )));
        app.update();
        assert!(
            app.world_mut()
                .query_filtered::<Entity, With<WarmPageSpare>>()
                .iter(app.world())
                .next()
                .is_some(),
            "spare should respawn after {delay}ms without raising Virtual max_delta"
        );
    }
}
