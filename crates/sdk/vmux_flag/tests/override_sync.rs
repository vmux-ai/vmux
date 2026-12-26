#![cfg(feature = "sync")]

use std::collections::BTreeMap;
use std::time::Duration;

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_flag::{
    ApplyFlagSnapshotRequest, ClearLocalFlagOverrideRequest, CloudFlagRule, FlagChanged,
    FlagCloudSnapshot, FlagDefinition, FlagEnvOverrides, FlagError, FlagIndex, FlagKey, FlagKind,
    FlagLocalOverrides, FlagOverrideFailed, FlagOverrideStore, FlagOverrideSyncPlugin, FlagPlugin,
    FlagSource, FlagState, FlagType, FlagValue, Flags, RegisterFlagRequest,
    SetLocalFlagOverrideRequest,
};
use vmux_path::AtomicFile;
use vmux_test::{TestDriver, TestTempDir};

#[derive(Resource, Default)]
struct ObservedChanges(Vec<FlagChanged>);

#[derive(Resource, Default)]
struct ObservedFailures(Vec<FlagError>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct SnapshotRead {
    enabled: bool,
    value: Option<FlagValue>,
    source: Option<FlagSource>,
}

fn definition(key: &str, default: FlagValue) -> FlagDefinition {
    FlagDefinition {
        key: FlagKey::from(key),
        kind: FlagKind::Release,
        default,
        owner: "platform".to_string(),
        description: format!("flag {key}"),
        requires: Vec::new(),
    }
}

fn observe_change(trigger: On<FlagChanged>, mut log: ResMut<ObservedChanges>) {
    log.0.push(trigger.event().clone());
}

fn observe_failure(trigger: On<FlagOverrideFailed>, mut log: ResMut<ObservedFailures>) {
    log.0.push(trigger.event().error.clone());
}

fn read_flag(app: &mut App, key: &str) -> SnapshotRead {
    let target = key.to_string();
    app.world_mut()
        .run_system_once(move |flags: Flags| SnapshotRead {
            enabled: flags.enabled(&target),
            value: flags.value(&target).cloned(),
            source: flags.source(&target),
        })
        .expect("read flag")
}

fn flag_state<'a>(world: &'a World, key: &str) -> Option<&'a FlagState> {
    let entity = world.get_resource::<FlagIndex>()?.0.get(key).copied()?;
    world.get::<FlagState>(entity)
}

#[test]
fn local_override_watcher_reloads_live() {
    let dir = TestTempDir::new("vmux-flag-sync").expect("tempdir");
    let override_path = dir.join("flag_overrides.json");

    let mut app = App::new();
    app.init_resource::<ObservedChanges>()
        .init_resource::<ObservedFailures>()
        .add_plugins((FlagPlugin, FlagOverrideSyncPlugin))
        .add_observer(observe_change)
        .add_observer(observe_failure);
    let world = app.world_mut();
    world
        .query::<&mut FlagOverrideStore>()
        .single_mut(world)
        .unwrap()
        .path = Some(override_path.clone());

    for def in [
        definition("feature.live", FlagValue::Bool(false)),
        definition("feature.limit", FlagValue::Int(10)),
        definition("feature.channel", FlagValue::String("stable".into())),
    ] {
        app.world_mut()
            .write_message(RegisterFlagRequest::from(def));
    }
    app.update();

    assert_eq!(
        read_flag(&mut app, "feature.live"),
        SnapshotRead {
            enabled: false,
            value: Some(FlagValue::Bool(false)),
            source: Some(FlagSource::Default),
        }
    );

    let mut external = FlagLocalOverrides::default();
    external
        .0
        .insert("feature.live".into(), FlagValue::Bool(true));
    external
        .0
        .insert("feature.limit".into(), FlagValue::Int(42));
    external
        .0
        .insert("feature.channel".into(), FlagValue::String("canary".into()));
    AtomicFile::write_encoded_private(&override_path, &external, |overrides| {
        String::try_from(overrides)
    })
    .expect("write external overrides");

    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.live").is_some_and(|state| state.enabled)
        })
        .unwrap();

    assert_eq!(
        read_flag(&mut app, "feature.live"),
        SnapshotRead {
            enabled: true,
            value: Some(FlagValue::Bool(true)),
            source: Some(FlagSource::Local),
        }
    );
    assert_eq!(
        read_flag(&mut app, "feature.limit"),
        SnapshotRead {
            enabled: true,
            value: Some(FlagValue::Int(42)),
            source: Some(FlagSource::Local),
        }
    );
    assert_eq!(
        read_flag(&mut app, "feature.channel"),
        SnapshotRead {
            enabled: true,
            value: Some(FlagValue::String("canary".into())),
            source: Some(FlagSource::Local),
        }
    );

    let changes = app.world().resource::<ObservedChanges>().0.clone();
    assert!(changes.contains(&FlagChanged {
        key: FlagKey::from("feature.live"),
        previous: FlagValue::Bool(false),
        current: FlagValue::Bool(true),
        source: FlagSource::Local,
    }));
    assert!(changes.contains(&FlagChanged {
        key: FlagKey::from("feature.limit"),
        previous: FlagValue::Int(10),
        current: FlagValue::Int(42),
        source: FlagSource::Local,
    }));
    assert!(changes.contains(&FlagChanged {
        key: FlagKey::from("feature.channel"),
        previous: FlagValue::String("stable".into()),
        current: FlagValue::String("canary".into()),
        source: FlagSource::Local,
    }));

    external.0.remove("feature.live");
    AtomicFile::write_encoded_private(&override_path, &external, |overrides| {
        String::try_from(overrides)
    })
    .expect("write unset override");

    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.live").is_some_and(|state| !state.enabled)
        })
        .unwrap();

    assert_eq!(
        read_flag(&mut app, "feature.live").source,
        Some(FlagSource::Default)
    );
    assert!(
        app.world()
            .resource::<ObservedChanges>()
            .0
            .contains(&FlagChanged {
                key: FlagKey::from("feature.live"),
                previous: FlagValue::Bool(true),
                current: FlagValue::Bool(false),
                source: FlagSource::Default,
            })
    );

    std::fs::remove_file(&override_path).expect("remove override file");
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.limit")
                .is_some_and(|state| state.source == FlagSource::Default)
        })
        .unwrap();
    assert_eq!(
        read_flag(&mut app, "feature.channel").value,
        Some(FlagValue::String("stable".into()))
    );
    assert!(app.world().resource::<ObservedFailures>().0.is_empty());
}

#[test]
fn local_override_requests_persist_atomically_without_feedback_loop() {
    let dir = TestTempDir::new("vmux-flag-persist").expect("tempdir");
    let override_path = dir.join("flag_overrides.json");

    let mut app = App::new();
    app.init_resource::<ObservedChanges>()
        .add_plugins(FlagPlugin)
        .add_observer(observe_change);
    let world = app.world_mut();
    world
        .query::<&mut FlagOverrideStore>()
        .single_mut(world)
        .unwrap()
        .path = Some(override_path.clone());

    app.world_mut()
        .write_message(RegisterFlagRequest::from(definition(
            "feature.persist",
            FlagValue::Bool(false),
        )));
    app.update();

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: FlagKey::from("feature.persist"),
        value: FlagValue::Bool(true),
    });
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |_| {
            FlagLocalOverrides::try_from(override_path.as_path())
                .ok()
                .and_then(|persisted| persisted.0.get("feature.persist").cloned())
                == Some(FlagValue::Bool(true))
        })
        .unwrap();

    assert!(override_path.is_file());
    let persisted = FlagLocalOverrides::try_from(override_path.as_path()).expect("read persisted");
    assert_eq!(
        persisted.0.get("feature.persist"),
        Some(&FlagValue::Bool(true))
    );
    let raw = std::fs::read_to_string(&override_path).expect("read raw json");
    assert!(raw.contains("\"feature.persist\": true"));

    assert!(
        TestDriver(&mut app)
            .drive_until(Duration::from_millis(160), |world| {
                world.resource::<ObservedChanges>().0.len() > 1
            })
            .is_err()
    );
    assert_eq!(app.world().resource::<ObservedChanges>().0.len(), 1);

    app.world_mut()
        .write_message(ClearLocalFlagOverrideRequest {
            key: FlagKey::from("feature.persist"),
        });
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |_| {
            FlagLocalOverrides::try_from(override_path.as_path())
                .is_ok_and(|persisted| persisted.0.is_empty())
        })
        .unwrap();

    let after_clear =
        FlagLocalOverrides::try_from(override_path.as_path()).expect("read after clear");
    assert!(after_clear.0.is_empty());
    assert_eq!(
        read_flag(&mut app, "feature.persist").source,
        Some(FlagSource::Default)
    );
    assert_eq!(app.world().resource::<ObservedChanges>().0.len(), 2);
}

#[test]
fn env_override_beats_local_override() {
    let dir = TestTempDir::new("vmux-flag-env").expect("tempdir");
    let override_path = dir.join("flag_overrides.json");

    let mut app = App::new();
    app.init_resource::<ObservedChanges>()
        .add_plugins(FlagPlugin)
        .add_observer(observe_change);
    let world = app.world_mut();
    world
        .query::<&mut FlagOverrideStore>()
        .single_mut(world)
        .unwrap()
        .path = Some(override_path.clone());
    *world
        .query::<&mut FlagEnvOverrides>()
        .single_mut(world)
        .unwrap() = FlagEnvOverrides::try_from("feature.cloud=false").expect("parse env override");

    for def in [
        definition("feature.cloud", FlagValue::Bool(false)),
        definition("feature.other", FlagValue::Bool(false)),
    ] {
        app.world_mut()
            .write_message(RegisterFlagRequest::from(def));
    }

    let mut rules = BTreeMap::new();
    rules.insert(
        "feature.cloud".to_string(),
        CloudFlagRule {
            default_value: Some(FlagValue::Bool(true)),
            default_variant: Some("cloud-v1".to_string()),
            targeting: Vec::new(),
            rollout: None,
        },
    );
    app.world_mut()
        .write_message(ApplyFlagSnapshotRequest::from(FlagCloudSnapshot {
            revision: 1,
            rules,
        }));
    app.update();

    assert_eq!(
        read_flag(&mut app, "feature.cloud"),
        SnapshotRead {
            enabled: false,
            value: Some(FlagValue::Bool(false)),
            source: Some(FlagSource::Env),
        }
    );

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: FlagKey::from("feature.cloud"),
        value: FlagValue::Bool(true),
    });
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |_| {
            FlagLocalOverrides::try_from(override_path.as_path())
                .ok()
                .and_then(|persisted| persisted.0.get("feature.cloud").cloned())
                == Some(FlagValue::Bool(true))
        })
        .unwrap();

    assert_eq!(
        read_flag(&mut app, "feature.cloud"),
        SnapshotRead {
            enabled: false,
            value: Some(FlagValue::Bool(false)),
            source: Some(FlagSource::Env),
        }
    );
    assert!(app.world().resource::<ObservedChanges>().0.is_empty());

    let mut external = FlagLocalOverrides::default();
    external
        .0
        .insert("feature.cloud".into(), FlagValue::Bool(true));
    external
        .0
        .insert("feature.other".into(), FlagValue::Bool(true));
    AtomicFile::write_encoded_private(&override_path, &external, |overrides| {
        String::try_from(overrides)
    })
    .expect("write external overrides");

    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.other").is_some_and(|state| state.enabled)
        })
        .unwrap();

    assert_eq!(
        read_flag(&mut app, "feature.cloud"),
        SnapshotRead {
            enabled: false,
            value: Some(FlagValue::Bool(false)),
            source: Some(FlagSource::Env),
        }
    );
    assert!(
        !app.world()
            .resource::<ObservedChanges>()
            .0
            .iter()
            .any(|change| change.key.0 == "feature.cloud")
    );

    let world = app.world_mut();
    world
        .query::<&mut FlagEnvOverrides>()
        .single_mut(world)
        .unwrap()
        .0
        .remove("feature.cloud");
    app.update();

    assert_eq!(
        read_flag(&mut app, "feature.cloud"),
        SnapshotRead {
            enabled: true,
            value: Some(FlagValue::Bool(true)),
            source: Some(FlagSource::Local),
        }
    );

    app.world_mut()
        .write_message(ClearLocalFlagOverrideRequest {
            key: FlagKey::from("feature.cloud"),
        });
    app.update();

    assert_eq!(
        read_flag(&mut app, "feature.cloud"),
        SnapshotRead {
            enabled: true,
            value: Some(FlagValue::Bool(true)),
            source: Some(FlagSource::Cloud),
        }
    );
}

#[test]
fn invalid_requests_and_corrupt_override_files_fail_safely_without_losing_state() {
    let dir = TestTempDir::new("vmux-flag-corrupt").expect("tempdir");
    let override_path = dir.join("flag_overrides.json");

    let mut app = App::new();
    app.init_resource::<ObservedChanges>()
        .init_resource::<ObservedFailures>()
        .add_plugins(FlagPlugin)
        .add_observer(observe_change)
        .add_observer(observe_failure);
    let world = app.world_mut();
    world
        .query::<&mut FlagOverrideStore>()
        .single_mut(world)
        .unwrap()
        .path = Some(override_path.clone());

    app.world_mut()
        .write_message(RegisterFlagRequest::from(definition(
            "feature.bool",
            FlagValue::Bool(false),
        )));
    app.update();

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: FlagKey::from("feature.bool"),
        value: FlagValue::Bool(true),
    });
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |_| {
            FlagLocalOverrides::try_from(override_path.as_path())
                .ok()
                .and_then(|persisted| persisted.0.get("feature.bool").cloned())
                == Some(FlagValue::Bool(true))
        })
        .unwrap();
    assert!(read_flag(&mut app, "feature.bool").enabled);

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: FlagKey::from("Bad.Key"),
        value: FlagValue::Bool(true),
    });
    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: FlagKey::from("unknown.flag"),
        value: FlagValue::Bool(true),
    });
    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: FlagKey::from("feature.bool"),
        value: FlagValue::Int(42),
    });
    app.update();

    let failures = app.world().resource::<ObservedFailures>().0.clone();
    assert!(failures.contains(&FlagError::InvalidKey("Bad.Key".into())));
    assert!(failures.contains(&FlagError::UnknownFlag("unknown.flag".into())));
    assert!(failures.contains(&FlagError::TypeMismatch {
        key: "feature.bool".into(),
        expected: FlagType::Boolean,
        actual: FlagType::Integer,
    }));
    assert!(read_flag(&mut app, "feature.bool").enabled);

    let baseline_failures = app.world().resource::<ObservedFailures>().0.len();
    AtomicFile::write_private(&override_path, b"{ corrupt json").expect("write corrupt json");
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world.resource::<ObservedFailures>().0[baseline_failures..]
                .iter()
                .any(|error| matches!(error, FlagError::ParseFailed { .. }))
        })
        .unwrap();
    assert!(read_flag(&mut app, "feature.bool").enabled);

    let baseline_failures = app.world().resource::<ObservedFailures>().0.len();
    AtomicFile::write_private(&override_path, b"{\"Bad Key\": true}")
        .expect("write invalid key json");
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world.resource::<ObservedFailures>().0[baseline_failures..]
                .contains(&FlagError::InvalidKey("Bad Key".into()))
        })
        .unwrap();
    assert!(read_flag(&mut app, "feature.bool").enabled);

    let baseline_failures = app.world().resource::<ObservedFailures>().0.len();
    AtomicFile::write_private(&override_path, b"{\"feature.bool\": 99}")
        .expect("write wrong type json");
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world.resource::<ObservedFailures>().0[baseline_failures..].contains(
                &FlagError::TypeMismatch {
                    key: "feature.bool".into(),
                    expected: FlagType::Boolean,
                    actual: FlagType::Integer,
                },
            )
        })
        .unwrap();
    assert!(read_flag(&mut app, "feature.bool").enabled);

    AtomicFile::write_private(&override_path, b"{\"feature.bool\": false}\n")
        .expect("write valid recovery json");
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.bool").is_some_and(|state| !state.enabled)
        })
        .unwrap();
    assert_eq!(
        read_flag(&mut app, "feature.bool").source,
        Some(FlagSource::Local)
    );
}
