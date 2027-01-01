#![cfg(feature = "sync")]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_flag::{
    ApplyFlagSnapshotRequest, ClearLocalFlagOverrideRequest, CloudFlagRule, CloudSnapshot,
    EnvOverrides, FlagError, FlagOverrideSyncPlugin, FlagPlugin, FlagType, Index, Key, Kind,
    LocalOverrides, OverrideFailed, OverrideStore, RegisterFlagRequest,
    SetLocalFlagOverrideRequest, Source, Spec, State, Value, ValueChanged,
};
use vmux_path::{AtomicEncoded, AtomicPublication, SecurePath};
use vmux_test::{
    App, Driver, EventRecorder, EventRecorderPlugin, ScheduleAmbiguityPlugin, TempDirEnvironment,
    TempDirPlugin, TestHarnessError,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct SnapshotRead {
    enabled: bool,
    value: Option<Value>,
    source: Option<Source>,
}

struct OverrideSyncFixture {
    app: App,
    override_path: PathBuf,
}

impl OverrideSyncFixture {
    fn new(prefix: &str, with_sync_plugin: bool) -> Self {
        let mut app = App::default().with_plugins((
            ScheduleAmbiguityPlugin::IGNORE,
            TempDirPlugin::new(prefix),
            FlagPlugin,
            EventRecorderPlugin::<ValueChanged>::default(),
            EventRecorderPlugin::<OverrideFailed>::default(),
        ));
        if with_sync_plugin {
            app.add_plugins(FlagOverrideSyncPlugin);
        }
        let override_path = app
            .assert_resource::<TempDirEnvironment>()
            .join("flag_overrides.json");
        let world = app.world_mut();
        world
            .query::<&mut OverrideStore>()
            .single_mut(world)
            .unwrap()
            .path = Some(override_path.clone());
        Self { app, override_path }
    }

    fn register(&mut self, key: &str, default: Value) {
        self.app
            .world_mut()
            .write_message(RegisterFlagRequest::from(Spec {
                key: Key::from(key),
                kind: Kind::Release,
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
            .run_system_once(move |index: Option<Res<Index>>, states: Query<&State>| {
                let state = index
                    .as_deref()
                    .and_then(|index| index.0.get(&target).copied())
                    .and_then(|entity| states.get(entity).ok());
                SnapshotRead {
                    enabled: state.is_some_and(|state| state.enabled),
                    value: state.map(|state| state.value.clone()),
                    source: state.map(|state| state.source),
                }
            })
            .expect("read flag")
    }

    fn drive_until(
        &mut self,
        timeout: Duration,
        predicate: impl FnMut(&World) -> bool,
    ) -> Result<usize, TestHarnessError> {
        Driver(&mut self.app.app).drive_until(timeout, predicate)
    }

    fn observed_changes(&self) -> &[ValueChanged] {
        &self.app.assert_resource::<EventRecorder<ValueChanged>>().0
    }

    fn observed_failures(&self) -> Vec<FlagError> {
        self.app
            .assert_resource::<EventRecorder<OverrideFailed>>()
            .0
            .iter()
            .map(|event| event.error.clone())
            .collect()
    }
}

fn flag_state<'a>(world: &'a World, key: &str) -> Option<&'a State> {
    let entity = world.get_resource::<Index>()?.0.get(key).copied()?;
    world.get::<State>(entity)
}

#[test]
fn local_override_watcher_reloads_live() {
    let mut fixture = OverrideSyncFixture::new("vmux-flag-sync", true);
    fixture.register("feature.live", Value::Bool(false));
    fixture.register("feature.limit", Value::Int(10));
    fixture.register("feature.channel", Value::String("stable".into()));
    fixture.app.update();

    assert_eq!(
        fixture.read("feature.live"),
        SnapshotRead {
            enabled: false,
            value: Some(Value::Bool(false)),
            source: Some(Source::Default),
        }
    );

    let mut external = LocalOverrides::default();
    external.0.insert("feature.live".into(), Value::Bool(true));
    external.0.insert("feature.limit".into(), Value::Int(42));
    external
        .0
        .insert("feature.channel".into(), Value::String("canary".into()));
    AtomicEncoded::try_from((
        fixture.override_path.as_path(),
        &external,
        SecurePath::PRIVATE_FILE_MODE,
        |overrides: &LocalOverrides| String::try_from(overrides),
    ))
    .map(|_| ())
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
            value: Some(Value::Bool(true)),
            source: Some(Source::Local),
        }
    );
    assert_eq!(
        fixture.read("feature.limit"),
        SnapshotRead {
            enabled: true,
            value: Some(Value::Int(42)),
            source: Some(Source::Local),
        }
    );
    assert_eq!(
        fixture.read("feature.channel"),
        SnapshotRead {
            enabled: true,
            value: Some(Value::String("canary".into())),
            source: Some(Source::Local),
        }
    );

    let changes = fixture.observed_changes();
    assert!(changes.contains(&ValueChanged {
        key: Key::from("feature.live"),
        previous: Value::Bool(false),
        current: Value::Bool(true),
        source: Source::Local,
    }));
    assert!(changes.contains(&ValueChanged {
        key: Key::from("feature.limit"),
        previous: Value::Int(10),
        current: Value::Int(42),
        source: Source::Local,
    }));
    assert!(changes.contains(&ValueChanged {
        key: Key::from("feature.channel"),
        previous: Value::String("stable".into()),
        current: Value::String("canary".into()),
        source: Source::Local,
    }));

    external.0.remove("feature.live");
    AtomicEncoded::try_from((
        fixture.override_path.as_path(),
        &external,
        SecurePath::PRIVATE_FILE_MODE,
        |overrides: &LocalOverrides| String::try_from(overrides),
    ))
    .map(|_| ())
    .expect("write unset override");

    fixture
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.live").is_some_and(|state| !state.enabled)
        })
        .unwrap();

    assert_eq!(fixture.read("feature.live").source, Some(Source::Default));
    assert!(fixture.observed_changes().contains(&ValueChanged {
        key: Key::from("feature.live"),
        previous: Value::Bool(true),
        current: Value::Bool(false),
        source: Source::Default,
    }));

    fs::remove_file(&fixture.override_path).expect("remove override file");
    fixture
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.limit").is_some_and(|state| state.source == Source::Default)
        })
        .unwrap();
    assert_eq!(
        fixture.read("feature.channel").value,
        Some(Value::String("stable".into()))
    );
    assert!(fixture.observed_failures().is_empty());
}

#[test]
fn local_override_requests_persist_atomically_without_feedback_loop() {
    let mut fixture = OverrideSyncFixture::new("vmux-flag-persist", false);
    fixture.register("feature.persist", Value::Bool(false));
    fixture.app.update();

    fixture
        .app
        .world_mut()
        .write_message(SetLocalFlagOverrideRequest {
            key: Key::from("feature.persist"),
            value: Value::Bool(true),
        });
    let override_path = fixture.override_path.clone();
    fixture
        .drive_until(Duration::from_secs(5), |_| {
            LocalOverrides::try_from(override_path.as_path())
                .ok()
                .and_then(|persisted| persisted.0.get("feature.persist").cloned())
                == Some(Value::Bool(true))
        })
        .unwrap();

    assert!(override_path.is_file());
    let persisted = LocalOverrides::try_from(override_path.as_path()).expect("read persisted");
    assert_eq!(persisted.0.get("feature.persist"), Some(&Value::Bool(true)));
    let raw = fs::read_to_string(&override_path).expect("read raw json");
    assert!(raw.contains("\"feature.persist\": true"));

    assert!(
        fixture
            .drive_until(Duration::from_millis(160), |world| {
                world.resource::<EventRecorder<ValueChanged>>().0.len() > 1
            })
            .is_err()
    );
    assert_eq!(fixture.observed_changes().len(), 1);

    fixture
        .app
        .world_mut()
        .write_message(ClearLocalFlagOverrideRequest {
            key: Key::from("feature.persist"),
        });
    fixture
        .drive_until(Duration::from_secs(5), |_| {
            LocalOverrides::try_from(override_path.as_path())
                .is_ok_and(|persisted| persisted.0.is_empty())
        })
        .unwrap();

    let after_clear = LocalOverrides::try_from(override_path.as_path()).expect("read after clear");
    assert!(after_clear.0.is_empty());
    assert_eq!(
        fixture.read("feature.persist").source,
        Some(Source::Default)
    );
    assert_eq!(fixture.observed_changes().len(), 2);
}

#[test]
fn env_override_beats_local_override() {
    let mut fixture = OverrideSyncFixture::new("vmux-flag-env", false);
    {
        let world = fixture.app.world_mut();
        *world
            .query::<&mut EnvOverrides>()
            .single_mut(world)
            .unwrap() = EnvOverrides::try_from("feature.cloud=false").expect("parse env override");
    }

    fixture.register("feature.cloud", Value::Bool(false));
    fixture.register("feature.other", Value::Bool(false));

    fixture
        .app
        .send(ApplyFlagSnapshotRequest::from(CloudSnapshot {
            revision: 1,
            rules: BTreeMap::from([(
                "feature.cloud".to_string(),
                CloudFlagRule {
                    default_value: Some(Value::Bool(true)),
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
            value: Some(Value::Bool(false)),
            source: Some(Source::Env),
        }
    );

    fixture
        .app
        .world_mut()
        .write_message(SetLocalFlagOverrideRequest {
            key: Key::from("feature.cloud"),
            value: Value::Bool(true),
        });
    let override_path = fixture.override_path.clone();
    fixture
        .drive_until(Duration::from_secs(5), |_| {
            LocalOverrides::try_from(override_path.as_path())
                .ok()
                .and_then(|persisted| persisted.0.get("feature.cloud").cloned())
                == Some(Value::Bool(true))
        })
        .unwrap();

    assert_eq!(
        fixture.read("feature.cloud"),
        SnapshotRead {
            enabled: false,
            value: Some(Value::Bool(false)),
            source: Some(Source::Env),
        }
    );
    assert!(fixture.observed_changes().is_empty());

    let mut external = LocalOverrides::default();
    external.0.insert("feature.cloud".into(), Value::Bool(true));
    external.0.insert("feature.other".into(), Value::Bool(true));
    AtomicEncoded::try_from((
        override_path.as_path(),
        &external,
        SecurePath::PRIVATE_FILE_MODE,
        |overrides: &LocalOverrides| String::try_from(overrides),
    ))
    .map(|_| ())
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
            value: Some(Value::Bool(false)),
            source: Some(Source::Env),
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
            .query::<&mut EnvOverrides>()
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
            value: Some(Value::Bool(true)),
            source: Some(Source::Local),
        }
    );

    fixture.app.send(ClearLocalFlagOverrideRequest {
        key: Key::from("feature.cloud"),
    });

    assert_eq!(
        fixture.read("feature.cloud"),
        SnapshotRead {
            enabled: true,
            value: Some(Value::Bool(true)),
            source: Some(Source::Cloud),
        }
    );
}

#[test]
fn invalid_requests_and_corrupt_override_files_fail_safely_without_losing_state() {
    let mut fixture = OverrideSyncFixture::new("vmux-flag-corrupt", false);
    fixture.register("feature.bool", Value::Bool(false));
    fixture.app.update();

    fixture
        .app
        .world_mut()
        .write_message(SetLocalFlagOverrideRequest {
            key: Key::from("feature.bool"),
            value: Value::Bool(true),
        });
    let override_path = fixture.override_path.clone();
    fixture
        .drive_until(Duration::from_secs(5), |_| {
            LocalOverrides::try_from(override_path.as_path())
                .ok()
                .and_then(|persisted| persisted.0.get("feature.bool").cloned())
                == Some(Value::Bool(true))
        })
        .unwrap();
    assert!(fixture.read("feature.bool").enabled);

    fixture
        .app
        .world_mut()
        .write_message(SetLocalFlagOverrideRequest {
            key: Key::from("Bad.Key"),
            value: Value::Bool(true),
        });
    fixture
        .app
        .world_mut()
        .write_message(SetLocalFlagOverrideRequest {
            key: Key::from("unknown.flag"),
            value: Value::Bool(true),
        });
    fixture.app.send(SetLocalFlagOverrideRequest {
        key: Key::from("feature.bool"),
        value: Value::Int(42),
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
    AtomicPublication::from((
        override_path.as_ref(),
        b"{ corrupt json".as_slice(),
        SecurePath::PRIVATE_FILE_MODE,
    ))
    .result
    .expect("write corrupt json");
    fixture
        .drive_until(Duration::from_secs(5), |world| {
            world.resource::<EventRecorder<OverrideFailed>>().0[baseline_failures..]
                .iter()
                .any(|event| matches!(event.error, FlagError::ParseFailed { .. }))
        })
        .unwrap();
    assert!(fixture.read("feature.bool").enabled);

    let baseline_failures = fixture.observed_failures().len();
    AtomicPublication::from((
        override_path.as_ref(),
        b"{\"Bad Key\": true}".as_slice(),
        SecurePath::PRIVATE_FILE_MODE,
    ))
    .result
    .expect("write invalid key json");
    fixture
        .drive_until(Duration::from_secs(5), |world| {
            world.resource::<EventRecorder<OverrideFailed>>().0[baseline_failures..]
                .iter()
                .any(|event| event.error == FlagError::InvalidKey("Bad Key".into()))
        })
        .unwrap();
    assert!(fixture.read("feature.bool").enabled);

    let baseline_failures = fixture.observed_failures().len();
    AtomicPublication::from((
        override_path.as_ref(),
        b"{\"feature.bool\": 99}".as_slice(),
        SecurePath::PRIVATE_FILE_MODE,
    ))
    .result
    .expect("write wrong type json");
    fixture
        .drive_until(Duration::from_secs(5), |world| {
            world.resource::<EventRecorder<OverrideFailed>>().0[baseline_failures..]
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

    AtomicPublication::from((
        override_path.as_ref(),
        b"{\"feature.bool\": false}\n".as_slice(),
        SecurePath::PRIVATE_FILE_MODE,
    ))
    .result
    .expect("write valid recovery json");
    fixture
        .drive_until(Duration::from_secs(5), |world| {
            flag_state(world, "feature.bool").is_some_and(|state| !state.enabled)
        })
        .unwrap();
    assert_eq!(fixture.read("feature.bool").source, Some(Source::Local));
}
