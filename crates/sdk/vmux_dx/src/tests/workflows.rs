use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use vmux_ecs::OperationBundle;

use super::Fixture;
use crate::debug::jobs::AcquiredLock;
use crate::environment::EnvVar;
use crate::steps::*;
use crate::target_lock::TryTargetLock;
use crate::*;
use std::ffi::OsStr;

#[test]
fn native_receipts_cannot_cross_their_captured_operation_when_a_step_is_reparented() {
    for detached in [false, true] {
        let mut fixture = Fixture::new();
        fixture.app.world_mut().spawn((
            Completed,
            OperationState::Succeeded,
            ChildOf(fixture.operation),
        ));
        let step = fixture.step("exit 99");
        fixture
            .app
            .world_mut()
            .entity_mut(step)
            .remove::<debug::Tool>();
        fixture.app.world_mut().entity_mut(step).insert((
            Running,
            Started {
                context: fixture.operation,
                attempt: 1,
            },
            NativeSubmitted,
            debug::Captured {
                root: fixture.operation,
                attempt: 1,
            },
        ));
        let mut environment = Environment::default();
        environment
            .values
            .remove(OsStr::new("VMUX_DX_OWNER_ORACLE"));
        let other = fixture
            .app
            .world_mut()
            .spawn((
                Accepted,
                OperationBundle::try_new("dx.fixture").unwrap().running(),
                Settings(environment),
            ))
            .id();
        if detached {
            fixture.app.world_mut().entity_mut(step).remove::<ChildOf>();
        } else {
            fixture
                .app
                .world_mut()
                .entity_mut(step)
                .insert(ChildOf(other));
        }
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<CliOutcome>(fixture.operation)
                .is_none()
        );
        fixture
            .app
            .world_mut()
            .entity_mut(step)
            .insert(ConfiguredToolPath {
                key: "VMUX_DX_OWNER_ORACLE",
                path: "wrong-owner".into(),
            });
        fixture.app.world_mut().write_message(Completion {
            entity: step,
            context: fixture.operation,
            attempt: 1,
            result: Ok(()),
        });
        fixture.app.update();
        assert!(
            EnvVar::from((
                &fixture.app.world().get::<Settings>(other).unwrap().0,
                "VMUX_DX_OWNER_ORACLE"
            ))
            .0
            .is_none()
        );
        assert!(fixture.app.world().get_entity(step).is_err());
        assert_eq!(
            fixture.app.world().get::<OperationState>(fixture.operation),
            Some(&OperationState::Failed)
        );
        let checkout = fixture
            .app
            .world()
            .get::<Checkout>(fixture.operation)
            .unwrap()
            .clone();
        let settings = fixture
            .app
            .world()
            .get::<Settings>(fixture.operation)
            .unwrap()
            .clone();
        let storage = fixture
            .app
            .world()
            .get::<Storage>(fixture.operation)
            .unwrap()
            .clone();
        fixture.operation = fixture
            .app
            .world_mut()
            .spawn((
                Accepted,
                OperationBundle::try_new("dx.fixture").unwrap().running(),
                checkout,
                settings,
                storage,
            ))
            .id();
        fixture.previous = None;
        fixture.step("printf recovered > recovered");
        assert_eq!(fixture.result(), 0);
        assert_eq!(
            fs::read_to_string(fixture.directory.path().join("recovered")).unwrap(),
            "recovered"
        );
    }
}

#[test]
fn acquired_lease_transfers_to_the_root_without_losing_exclusion() {
    let mut fixture = Fixture::new();
    fixture.app.world_mut().spawn((
        debug::Acquire { inherit: false },
        OperationState::Pending,
        ChildOf(fixture.operation),
        Attempt(1),
    ));
    assert_eq!(fixture.result(), 0);
    let checkout = fixture
        .app
        .world()
        .get::<Checkout>(fixture.operation)
        .unwrap()
        .clone();
    assert!(
        TryTargetLock::try_from((checkout.root.as_path(), checkout.target.as_path()))
            .unwrap()
            .0
            .is_none()
    );
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.operation)
        .remove::<Lease>();
    assert!(
        TryTargetLock::try_from((checkout.root.as_path(), checkout.target.as_path()))
            .unwrap()
            .0
            .is_some()
    );
}

#[test]
fn discarded_acquired_lease_releases_exclusion_after_the_request_drains() {
    for disposition in [
        OperationState::Canceled,
        OperationState::Failed,
        OperationState::Running,
    ] {
        let mut fixture = Fixture::new();
        let step = fixture
            .app
            .world_mut()
            .spawn((
                debug::Acquire { inherit: false },
                OperationState::Pending,
                ChildOf(fixture.operation),
                Attempt(1),
            ))
            .id();
        let checkout = fixture
            .app
            .world()
            .get::<Checkout>(fixture.operation)
            .unwrap()
            .clone();
        let deadline = Instant::now() + Duration::from_secs(5);
        while fixture.app.world().get::<Lease>(step).is_none() {
            fixture.app.update();
            assert!(Instant::now() < deadline, "lease candidate did not arrive");
            thread::park_timeout(Duration::from_millis(5));
        }
        if disposition == OperationState::Running {
            let other = fixture.app.world_mut().spawn_empty().id();
            fixture
                .app
                .world_mut()
                .entity_mut(step)
                .insert(ChildOf(other));
        } else {
            fixture
                .app
                .world_mut()
                .entity_mut(fixture.operation)
                .insert(disposition);
        }
        loop {
            fixture.app.update();
            if fixture.app.world().get::<Completed>(step).is_some()
                || fixture.app.world().get_entity(step).is_err()
            {
                break;
            }
            assert!(Instant::now() < deadline, "discarded lease did not drain");
            thread::park_timeout(Duration::from_millis(5));
        }
        assert!(
            fixture
                .app
                .world()
                .get::<Lease>(fixture.operation)
                .is_none()
        );
        assert!(
            TryTargetLock::try_from((checkout.root.as_path(), checkout.target.as_path()))
                .unwrap()
                .0
                .is_some()
        );
    }
}

#[test]
fn discarded_unconsumed_lock_receipts_release_exclusion_after_completion() {
    for disposition in [OperationState::Canceled, OperationState::Failed] {
        let mut fixture = Fixture::new();
        fixture.app.add_observer(
            move |receipt: On<Add<AcquiredLock>>,
                  parents: Query<&ChildOf>,
                  mut roots: Query<&mut OperationState, With<Accepted>>| {
                let request = parents.get(receipt.entity).unwrap().parent();
                let root = parents.get(request).unwrap().parent();
                *roots.get_mut(root).unwrap() = disposition.clone();
            },
        );
        let step = fixture
            .app
            .world_mut()
            .spawn((
                debug::Acquire { inherit: false },
                OperationState::Pending,
                ChildOf(fixture.operation),
                Attempt(1),
            ))
            .id();
        let checkout = fixture
            .app
            .world()
            .get::<Checkout>(fixture.operation)
            .unwrap()
            .clone();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            fixture.app.update();
            if fixture.app.world().get::<Completed>(step).is_some() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "unconsumed lock did not complete"
            );
            thread::park_timeout(Duration::from_millis(5));
        }
        assert!(
            fixture
                .app
                .world()
                .get::<Lease>(fixture.operation)
                .is_none()
        );
        assert!(
            TryTargetLock::try_from((checkout.root.as_path(), checkout.target.as_path()))
                .unwrap()
                .0
                .is_some()
        );
    }
}
