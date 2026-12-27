#![cfg(feature = "sync")]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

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
use vmux_test::{
    EventRecorder, EventRecorderPlugin, ScheduleAmbiguityPlugin, TempDirEnvironment, TempDirPlugin,
    TestApp, TestDriver, TestHarnessError,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct SnapshotRead {
    enabled: bool,
    value: Option<FlagValue>,
    source: Option<FlagSource>,
}

struct OverrideSyncFixture {
    app: TestApp,
    override_path: PathBuf,
}

impl OverrideSyncFixture {
    fn new(prefix: &str, with_sync_plugin: bool) -> Self {
        let mut app = TestApp::default().with_plugins((
            ScheduleAmbiguityPlugin::IGNORE,
            TempDirPlugin::new(prefix),
            FlagPlugin,
            EventRecorderPlugin::<FlagChanged>::default(),
            EventRecorderPlugin::<FlagOverrideFailed>::default(),
        ));
        if with_sync_plugin {
            app.add_plugins(FlagOverrideSyncPlugin);
        }
        let override_path = app
            .assert_resource::<TempDirEnvironment>()
            .join("flag_overrides.json");
        let world = app.world_mut();
        world
            .query::<&mut FlagOverrideStore>()
            .single_mut(world)
            .unwrap()
            .path = Some(override_path.clone());
        Self { app, override_path }
    }

    fn register(&mut self, key: &str, default: FlagValue) {
        self.app
            .world_mut()
            .write_message(RegisterFlagRequest::from(FlagDefinition {
                key: FlagKey::from(key),
                kind: FlagKind::Release,
                default,
                owner: "platform".to_string(),
                description: format!("flag {key}"),
                requires: Vec::new(),
            }));
    }

    fn read(&mut self, key: &str) -> SnapshotRead {
        let target = key.to_string();
        self.app
            .world_mut()
            .run_system_once(move |flags: Flags| SnapshotRead {
                enabled: flags.enabled(&target),
                value: flags.value(&target).cloned(),
                source: flags.source(&target),
            })
            .expect("read flag")
    }

    fn drive_until(
        &mut self,
        timeout: Duration,
        predicate: impl FnMut(&World) -> bool,
    ) -> Result<usize, TestHarnessError> {
        TestDriver(&mut self.app.app).drive_until(timeout, predicate)
    }

    fn observed_changes(&self) -> &[FlagChanged] {
        &self.app.assert_resource::<EventRecorder<FlagChanged>>().0
    }

    fn observed_failures(&self) -> Vec<FlagError> {
        self.app
            .assert_resource::<EventRecorder<FlagOverrideFailed>>()
            .0
            .iter()
            .map(|event| event.error.clone())
            .collect()
    }
}

fn flag_state<'a>(world: &'a World, key: &str) -> Option<&'a FlagState> {
    let entity = world.get_resource::<FlagIndex>()?.0.get(key).copied()?;
    world.get::<FlagState>(entity)
}

#[test]
fn local_override_watcher_reloads_live() {
    let mut fixture = OverrideSyncFixture::new("vmux-flag-sync", true);
    fixture.register("feature.live", FlagValue::Bool(false));
    fixture.register("feature.limit", FlagValue::Int(10));
    fixture.register("feature.channel", FlagValue::String("stable".into()));
    fixture.app.update();

    assert_eq!(
        fixture.read("feature.live"),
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
    AtomicFile::write_encoded_private(&fixture.override_path, &external, |overrides| {
        String::try_from(overrides)
    })
    .expect("write external overrides");

    fixture
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.live").is_some_and(|state| state.enabled)
        })
        .unwrap();

    assert_eq!(
        fixture.read("feature.live"),
        SnapshotRead {
            enabled: true,
            value: Some(FlagValue::Bool(true)),
            source: Some(FlagSource::Local),
        }
    );
    assert_eq!(
        fixture.read("feature.limit"),
        SnapshotRead {
            enabled: true,
            value: Some(FlagValue::Int(42)),
            source: Some(FlagSource::Local),
        }
    );
    assert_eq!(
        fixture.read("feature.channel"),
        SnapshotRead {
            enabled: true,
            value: Some(FlagValue::String("canary".into())),
            source: Some(FlagSource::Local),
        }
    );

    let changes = fixture.observed_changes();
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
    AtomicFile::write_encoded_private(&fixture.override_path, &external, |overrides| {
        String::try_from(overrides)
    })
    .expect("write unset override");

    fixture
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.live").is_some_and(|state| !state.enabled)
        })
        .unwrap();

    assert_eq!(
        fixture.read("feature.live").source,
        Some(FlagSource::Default)
    );
    assert!(fixture.observed_changes().contains(&FlagChanged {
        key: FlagKey::from("feature.live"),
        previous: FlagValue::Bool(true),
        current: FlagValue::Bool(false),
        source: FlagSource::Default,
    }));

    std::fs::remove_file(&fixture.override_path).expect("remove override file");
    fixture
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.limit")
                .is_some_and(|state| state.source == FlagSource::Default)
        })
        .unwrap();
    assert_eq!(
        fixture.read("feature.channel").value,
        Some(FlagValue::String("stable".into()))
    );
    assert!(fixture.observed_failures().is_empty());
}

#[test]
fn local_override_requests_persist_atomically_without_feedback_loop() {
    let mut fixture = OverrideSyncFixture::new("vmux-flag-persist", false);
    fixture.register("feature.persist", FlagValue::Bool(false));
    fixture.app.update();

    fixture
        .app
        .world_mut()
        .write_message(SetLocalFlagOverrideRequest {
            key: FlagKey::from("feature.persist"),
            value: FlagValue::Bool(true),
        });
    let override_path = fixture.override_path.clone();
    fixture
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
        fixture
            .drive_until(Duration::from_millis(160), |world| {
                world.resource::<EventRecorder<FlagChanged>>().0.len() > 1
            })
            .is_err()
    );
    assert_eq!(fixture.observed_changes().len(), 1);

    fixture
        .app
        .world_mut()
        .write_message(ClearLocalFlagOverrideRequest {
            key: FlagKey::from("feature.persist"),
        });
    fixture
        .drive_until(Duration::from_secs(5), |_| {
            FlagLocalOverrides::try_from(override_path.as_path())
                .is_ok_and(|persisted| persisted.0.is_empty())
        })
        .unwrap();

    let after_clear =
        FlagLocalOverrides::try_from(override_path.as_path()).expect("read after clear");
    assert!(after_clear.0.is_empty());
    assert_eq!(
        fixture.read("feature.persist").source,
        Some(FlagSource::Default)
    );
    assert_eq!(fixture.observed_changes().len(), 2);
}

#[test]
fn env_override_beats_local_override() {
    let mut fixture = OverrideSyncFixture::new("vmux-flag-env", false);
    {
        let world = fixture.app.world_mut();
        *world
            .query::<&mut FlagEnvOverrides>()
            .single_mut(world)
            .unwrap() =
            FlagEnvOverrides::try_from("feature.cloud=false").expect("parse env override");
    }

    fixture.register("feature.cloud", FlagValue::Bool(false));
    fixture.register("feature.other", FlagValue::Bool(false));

    fixture
        .app
        .send(ApplyFlagSnapshotRequest::from(FlagCloudSnapshot {
            revision: 1,
            rules: BTreeMap::from([(
                "feature.cloud".to_string(),
                CloudFlagRule {
                    default_value: Some(FlagValue::Bool(true)),
                    default_variant: Some("cloud-v1".to_string()),
                    targeting: Vec::new(),
                    rollout: None,
                },
            )]),
        }));

    assert_eq!(
        fixture.read("feature.cloud"),
        SnapshotRead {
            enabled: false,
            value: Some(FlagValue::Bool(false)),
            source: Some(FlagSource::Env),
        }
    );

    fixture
        .app
        .world_mut()
        .write_message(SetLocalFlagOverrideRequest {
            key: FlagKey::from("feature.cloud"),
            value: FlagValue::Bool(true),
        });
    let override_path = fixture.override_path.clone();
    fixture
        .drive_until(Duration::from_secs(5), |_| {
            FlagLocalOverrides::try_from(override_path.as_path())
                .ok()
                .and_then(|persisted| persisted.0.get("feature.cloud").cloned())
                == Some(FlagValue::Bool(true))
        })
        .unwrap();

    assert_eq!(
        fixture.read("feature.cloud"),
        SnapshotRead {
            enabled: false,
            value: Some(FlagValue::Bool(false)),
            source: Some(FlagSource::Env),
        }
    );
    assert!(fixture.observed_changes().is_empty());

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

    fixture
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.other").is_some_and(|state| state.enabled)
        })
        .unwrap();

    assert_eq!(
        fixture.read("feature.cloud"),
        SnapshotRead {
            enabled: false,
            value: Some(FlagValue::Bool(false)),
            source: Some(FlagSource::Env),
        }
    );
    assert!(
        !fixture
            .observed_changes()
            .iter()
            .any(|change| change.key.0 == "feature.cloud")
    );

    {
        let world = fixture.app.world_mut();
        world
            .query::<&mut FlagEnvOverrides>()
            .single_mut(world)
            .unwrap()
            .0
            .remove("feature.cloud");
    }
    fixture.app.update();

    assert_eq!(
        fixture.read("feature.cloud"),
        SnapshotRead {
            enabled: true,
            value: Some(FlagValue::Bool(true)),
            source: Some(FlagSource::Local),
        }
    );

    fixture.app.send(ClearLocalFlagOverrideRequest {
        key: FlagKey::from("feature.cloud"),
    });

    assert_eq!(
        fixture.read("feature.cloud"),
        SnapshotRead {
            enabled: true,
            value: Some(FlagValue::Bool(true)),
            source: Some(FlagSource::Cloud),
        }
    );
}

#[test]
fn invalid_requests_and_corrupt_override_files_fail_safely_without_losing_state() {
    let mut fixture = OverrideSyncFixture::new("vmux-flag-corrupt", false);
    fixture.register("feature.bool", FlagValue::Bool(false));
    fixture.app.update();

    fixture
        .app
        .world_mut()
        .write_message(SetLocalFlagOverrideRequest {
            key: FlagKey::from("feature.bool"),
            value: FlagValue::Bool(true),
        });
    let override_path = fixture.override_path.clone();
    fixture
        .drive_until(Duration::from_secs(5), |_| {
            FlagLocalOverrides::try_from(override_path.as_path())
                .ok()
                .and_then(|persisted| persisted.0.get("feature.bool").cloned())
                == Some(FlagValue::Bool(true))
        })
        .unwrap();
    assert!(fixture.read("feature.bool").enabled);

    fixture
        .app
        .world_mut()
        .write_message(SetLocalFlagOverrideRequest {
            key: FlagKey::from("Bad.Key"),
            value: FlagValue::Bool(true),
        });
    fixture
        .app
        .world_mut()
        .write_message(SetLocalFlagOverrideRequest {
            key: FlagKey::from("unknown.flag"),
            value: FlagValue::Bool(true),
        });
    fixture.app.send(SetLocalFlagOverrideRequest {
        key: FlagKey::from("feature.bool"),
        value: FlagValue::Int(42),
    });

    let failures = fixture.observed_failures();
    assert!(failures.contains(&FlagError::InvalidKey("Bad.Key".into())));
    assert!(failures.contains(&FlagError::UnknownFlag("unknown.flag".into())));
    assert!(failures.contains(&FlagError::TypeMismatch {
        key: "feature.bool".into(),
        expected: FlagType::Boolean,
        actual: FlagType::Integer,
    }));
    assert!(fixture.read("feature.bool").enabled);

    let baseline_failures = fixture.observed_failures().len();
    AtomicFile::write_private(&override_path, b"{ corrupt json").expect("write corrupt json");
    fixture
        .drive_until(Duration::from_secs(5), |world| {
            world.resource::<EventRecorder<FlagOverrideFailed>>().0[baseline_failures..]
                .iter()
                .any(|event| matches!(event.error, FlagError::ParseFailed { .. }))
        })
        .unwrap();
    assert!(fixture.read("feature.bool").enabled);

    let baseline_failures = fixture.observed_failures().len();
    AtomicFile::write_private(&override_path, b"{\"Bad Key\": true}")
        .expect("write invalid key json");
    fixture
        .drive_until(Duration::from_secs(5), |world| {
            world.resource::<EventRecorder<FlagOverrideFailed>>().0[baseline_failures..]
                .iter()
                .any(|event| event.error == FlagError::InvalidKey("Bad Key".into()))
        })
        .unwrap();
    assert!(fixture.read("feature.bool").enabled);

    let baseline_failures = fixture.observed_failures().len();
    AtomicFile::write_private(&override_path, b"{\"feature.bool\": 99}")
        .expect("write wrong type json");
    fixture
        .drive_until(Duration::from_secs(5), |world| {
            world.resource::<EventRecorder<FlagOverrideFailed>>().0[baseline_failures..]
                .iter()
                .any(|event| {
                    event.error
                        == FlagError::TypeMismatch {
                            key: "feature.bool".into(),
                            expected: FlagType::Boolean,
                            actual: FlagType::Integer,
                        }
                })
        })
        .unwrap();
    assert!(fixture.read("feature.bool").enabled);

    AtomicFile::write_private(&override_path, b"{\"feature.bool\": false}\n")
        .expect("write valid recovery json");
    fixture
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.bool").is_some_and(|state| !state.enabled)
        })
        .unwrap();
    assert_eq!(fixture.read("feature.bool").source, Some(FlagSource::Local));
}
