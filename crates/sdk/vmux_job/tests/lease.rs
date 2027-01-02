use std::time::Duration;

use bevy_app::App;
use bevy_ecs::message::{Message, Messages};
use vmux_ecs::time::{Clock, ClockAdvanced};
use vmux_job::{
    AcquireLeaseRequest, LeaseDenialReason, LeaseDenied, LeaseExpired, LeaseExpiry, LeaseGranted,
    LeaseHolder, LeaseKey, LeasePlugin, LeaseState, ReleaseLeaseRequest, RenewLeaseRequest,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ResourceId(&'static str);

fn drain<M: Message>(app: &mut App) -> Vec<M> {
    app.world_mut()
        .resource_mut::<Messages<M>>()
        .drain()
        .collect()
}

#[test]
fn exclusive_acquire_deny_renew_expire_and_reacquire_lifecycle() {
    let clock = Clock::from(10_000);
    let mut app = App::new();
    app.insert_resource(clock.clone()).add_plugins((
        LeasePlugin::<ResourceId>::default(),
        LeasePlugin::<ResourceId>::default(),
    ));

    app.world_mut().write_message(AcquireLeaseRequest {
        key: ResourceId("db"),
        holder: "worker-a".into(),
        ttl_ms: 500,
    });
    app.update();

    let granted = drain::<LeaseGranted<ResourceId>>(&mut app);
    assert_eq!(granted.len(), 1);
    let lease_entity = granted[0].entity;
    assert_eq!(granted[0].expires_at_ms, 10_500);
    assert_eq!(
        app.world().get::<LeaseKey<ResourceId>>(lease_entity),
        Some(&LeaseKey(ResourceId("db")))
    );
    assert_eq!(
        app.world().get::<LeaseHolder>(lease_entity),
        Some(&LeaseHolder("worker-a".into()))
    );
    assert_eq!(
        app.world().get::<LeaseExpiry>(lease_entity),
        Some(&LeaseExpiry {
            expires_at_ms: 10_500,
        })
    );
    assert_eq!(
        app.world().get::<LeaseState>(lease_entity),
        Some(&LeaseState::Active)
    );

    app.world_mut().write_message(AcquireLeaseRequest {
        key: ResourceId("db"),
        holder: "worker-b".into(),
        ttl_ms: 500,
    });
    app.update();

    assert!(drain::<LeaseGranted<ResourceId>>(&mut app).is_empty());
    let denied = drain::<LeaseDenied<ResourceId>>(&mut app);
    assert_eq!(denied.len(), 1);
    assert_eq!(
        denied[0].reason,
        LeaseDenialReason::HeldByOther {
            current_holder: "worker-a".into(),
        }
    );

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(300)));
    app.world_mut().write_message(RenewLeaseRequest {
        key: ResourceId("db"),
        holder: "worker-a".into(),
        ttl_ms: 500,
    });
    app.update();

    let renewed = drain::<LeaseGranted<ResourceId>>(&mut app);
    assert_eq!(renewed.len(), 1);
    assert_eq!(renewed[0].entity, lease_entity);
    assert_eq!(renewed[0].expires_at_ms, 10_800);

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(500)));
    app.world_mut().write_message(AcquireLeaseRequest {
        key: ResourceId("db"),
        holder: "worker-b".into(),
        ttl_ms: 400,
    });
    app.update();

    let expired = drain::<LeaseExpired<ResourceId>>(&mut app);
    assert_eq!(expired.len(), 1);
    assert_eq!(expired[0].holder, "worker-a");
    assert_eq!(expired[0].expired_at_ms, 10_800);

    let reacquired = drain::<LeaseGranted<ResourceId>>(&mut app);
    assert_eq!(reacquired.len(), 1);
    assert_eq!(reacquired[0].entity, lease_entity);
    assert_eq!(reacquired[0].holder, "worker-b");
    assert_eq!(reacquired[0].expires_at_ms, 11_200);
    assert_eq!(
        app.world().get::<LeaseState>(lease_entity),
        Some(&LeaseState::Active)
    );
}

#[test]
fn same_frame_contention_and_explicit_release_hand_off_cleanly() {
    let clock = Clock::from(2_000);
    let mut app = App::new();
    app.insert_resource(clock)
        .add_plugins(LeasePlugin::<ResourceId>::default());

    app.world_mut().write_message(AcquireLeaseRequest {
        key: ResourceId("vault"),
        holder: "first".into(),
        ttl_ms: 1_000,
    });
    app.world_mut().write_message(AcquireLeaseRequest {
        key: ResourceId("vault"),
        holder: "second".into(),
        ttl_ms: 1_000,
    });
    app.update();

    let granted = drain::<LeaseGranted<ResourceId>>(&mut app);
    let denied = drain::<LeaseDenied<ResourceId>>(&mut app);
    assert_eq!(granted.len(), 1);
    assert_eq!(granted[0].holder, "first");
    assert_eq!(denied.len(), 1);
    assert_eq!(denied[0].holder, "second");

    let lease_entity = granted[0].entity;

    app.world_mut().write_message(ReleaseLeaseRequest {
        key: ResourceId("vault"),
        holder: "second".into(),
    });
    app.update();
    assert_eq!(
        drain::<LeaseDenied<ResourceId>>(&mut app)[0].reason,
        LeaseDenialReason::HeldByOther {
            current_holder: "first".into(),
        }
    );
    assert_eq!(
        app.world().get::<LeaseState>(lease_entity),
        Some(&LeaseState::Active)
    );

    app.world_mut().write_message(ReleaseLeaseRequest {
        key: ResourceId("vault"),
        holder: "first".into(),
    });
    app.update();
    assert!(drain::<LeaseDenied<ResourceId>>(&mut app).is_empty());
    assert_eq!(
        app.world().get::<LeaseState>(lease_entity),
        Some(&LeaseState::Released)
    );

    app.world_mut().write_message(RenewLeaseRequest {
        key: ResourceId("vault"),
        holder: "first".into(),
        ttl_ms: 500,
    });
    app.update();
    assert_eq!(
        drain::<LeaseDenied<ResourceId>>(&mut app)[0].reason,
        LeaseDenialReason::NotActive {
            state: LeaseState::Released,
        }
    );

    app.world_mut().write_message(AcquireLeaseRequest {
        key: ResourceId("vault"),
        holder: "second".into(),
        ttl_ms: 0,
    });
    app.update();
    assert_eq!(
        drain::<LeaseDenied<ResourceId>>(&mut app)[0].reason,
        LeaseDenialReason::InvalidTtl
    );
}
