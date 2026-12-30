#![cfg(feature = "ecs")]

use std::collections::BTreeMap;
use std::slice;

use bevy_app::Update;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_flag::{
    ApplyFlagSnapshotRequest, AttributeCondition, CONTEXT_ACCOUNT_ID, CONTEXT_ARCH,
    CONTEXT_INSTALLATION_ID, CONTEXT_OS, CONTEXT_PLAN, ClearLocalFlagOverrideRequest,
    CloudFlagRule, CloudSnapshot, Context, EnvOverrides, Exposure, FlagClass, FlagLifecycle,
    FlagOfflinePolicy, FlagPlugin, FlagSet, FlagType, Index, Key, Kind, MatchOperator,
    RecordFlagExposureRequest, RegisterFlagRequest, RolloutRule, SetLocalFlagOverrideRequest,
    Source, Spec, State, TargetingRule, Value, ValueChanged,
};
use vmux_test::{App, EventRecorder, EventRecorderPlugin, ScheduleAmbiguityPlugin};

#[derive(Resource, Default)]
struct GatedCounter(u32);

struct SnapshotRead {
    enabled: bool,
    value: Option<Value>,
    source: Option<Source>,
    variant: Option<String>,
}

struct FlagFixture {
    app: App,
}

impl FlagFixture {
    fn new() -> Self {
        Self {
            app: App::default().with_plugins((
                ScheduleAmbiguityPlugin::IGNORE,
                FlagPlugin,
                EventRecorderPlugin::<ValueChanged>::default(),
                EventRecorderPlugin::<Exposure>::default(),
            )),
        }
    }

    fn register(&mut self, key: &str, default: Value, requires: &[&str]) {
        self.app
            .world_mut()
            .write_message(RegisterFlagRequest::from(definition(
                key, default, requires,
            )));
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
                    variant: state.and_then(|state| state.variant.clone()),
                }
            })
            .expect("read flag")
    }

    fn apply_snapshot(&mut self, revision: u64, rules: BTreeMap<String, CloudFlagRule>) {
        self.app.send(ApplyFlagSnapshotRequest::from(CloudSnapshot {
            revision,
            rules,
        }));
    }

    fn set_local(&mut self, key: &str, value: Value) {
        self.app.send(SetLocalFlagOverrideRequest {
            key: Key::from(key),
            value,
        });
    }

    fn clear_local(&mut self, key: &str) {
        self.app.send(ClearLocalFlagOverrideRequest {
            key: Key::from(key),
        });
    }

    fn set_env(&mut self, key: &str, value: Value) {
        let world = self.app.world_mut();
        world
            .query::<&mut EnvOverrides>()
            .single_mut(world)
            .unwrap()
            .0
            .insert(key.to_string(), value);
        self.app.update();
    }

    fn remove_env(&mut self, key: &str) {
        let world = self.app.world_mut();
        world
            .query::<&mut EnvOverrides>()
            .single_mut(world)
            .unwrap()
            .0
            .remove(key);
        self.app.update();
    }

    fn context(&mut self) -> Context {
        let world = self.app.world_mut();
        world.query::<&Context>().single(world).unwrap().clone()
    }

    fn update_context(&mut self, update: impl FnOnce(&mut Context)) {
        let world = self.app.world_mut();
        let mut ctx = world.query::<&mut Context>().single_mut(world).unwrap();
        update(&mut ctx);
        self.app.update();
    }

    fn observed_changes(&self) -> &[ValueChanged] {
        &self.app.assert_resource::<EventRecorder<ValueChanged>>().0
    }

    fn observed_exposures(&self) -> &[Exposure] {
        &self.app.assert_resource::<EventRecorder<Exposure>>().0
    }
}

fn definition(key: &str, default: Value, requires: &[&str]) -> Spec {
    Spec {
        key: Key::from(key),
        kind: Kind::Release,
        default,
        owner: "platform".to_string(),
        description: format!("flag {key}"),
        requires: requires.iter().map(|entry| (*entry).to_string()).collect(),
    }
}

fn increment_gated(mut counter: ResMut<GatedCounter>) {
    counter.0 += 1;
}

#[test]
fn env_override_parsing_supports_typed_values_and_rejects_malformed_entries() {
    let parsed = EnvOverrides::try_from(
        "a=1, b=0, c=true, d=false, e=on, f=off, g=yes, h=no, limit=42, neg=-7, mode=frost, literal=\"true\", empty=",
    )
    .expect("parse valid VMUX_FLAG string");

    assert_eq!(parsed.0.get("a"), Some(&Value::Bool(true)));
    assert_eq!(parsed.0.get("b"), Some(&Value::Bool(false)));
    assert_eq!(parsed.0.get("c"), Some(&Value::Bool(true)));
    assert_eq!(parsed.0.get("d"), Some(&Value::Bool(false)));
    assert_eq!(parsed.0.get("e"), Some(&Value::Bool(true)));
    assert_eq!(parsed.0.get("f"), Some(&Value::Bool(false)));
    assert_eq!(parsed.0.get("g"), Some(&Value::Bool(true)));
    assert_eq!(parsed.0.get("h"), Some(&Value::Bool(false)));
    assert_eq!(parsed.0.get("limit"), Some(&Value::Int(42)));
    assert_eq!(parsed.0.get("neg"), Some(&Value::Int(-7)));
    assert_eq!(
        parsed.0.get("mode"),
        Some(&Value::String("frost".to_string()))
    );
    assert_eq!(
        parsed.0.get("literal"),
        Some(&Value::String("true".to_string()))
    );
    assert_eq!(parsed.0.get("empty"), Some(&Value::String(String::new())));

    let blank = EnvOverrides::try_from("  , , ").expect("parse blank VMUX_FLAG");
    assert!(blank.0.is_empty());

    assert!(EnvOverrides::try_from("missing_equals").is_err());
    assert!(EnvOverrides::try_from("=1").is_err());
    assert!(EnvOverrides::try_from("bad key=1").is_err());
}

#[test]
fn precedence_enforces_env_over_local_over_cloud_over_default() {
    let mut fixture = FlagFixture::new();
    fixture.register("feature.search", Value::Bool(false), &[]);
    fixture.app.update();

    let initial = fixture.read("feature.search");
    assert!(!initial.enabled);
    assert_eq!(initial.value, Some(Value::Bool(false)));
    assert_eq!(initial.source, Some(Source::Default));

    fixture.apply_snapshot(
        1,
        BTreeMap::from([(
            "feature.search".to_string(),
            CloudFlagRule {
                default_value: Some(Value::Bool(true)),
                default_variant: Some("cloud-v1".to_string()),
                targeting: Vec::new(),
                rollout: None,
            },
        )]),
    );

    let from_cloud = fixture.read("feature.search");
    assert!(from_cloud.enabled);
    assert_eq!(from_cloud.source, Some(Source::Cloud));
    assert_eq!(from_cloud.variant.as_deref(), Some("cloud-v1"));

    fixture.set_local("feature.search", Value::Bool(false));
    let from_local = fixture.read("feature.search");
    assert!(!from_local.enabled);
    assert_eq!(from_local.source, Some(Source::Local));

    fixture.set_env("feature.search", Value::Bool(true));
    let from_env = fixture.read("feature.search");
    assert!(from_env.enabled);
    assert_eq!(from_env.source, Some(Source::Env));

    fixture.remove_env("feature.search");
    assert_eq!(fixture.read("feature.search").source, Some(Source::Local));

    fixture.clear_local("feature.search");
    assert_eq!(fixture.read("feature.search").source, Some(Source::Cloud));
    assert!(fixture.read("feature.search").enabled);
}

#[test]
fn prerequisites_cascade_disable_and_break_cycles_safely() {
    let mut fixture = FlagFixture::new();
    for (key, requires) in [
        ("root", &[][..]),
        ("mid", &["root"][..]),
        ("leaf", &["mid"][..]),
        ("diamond_a", &["root"][..]),
        ("diamond_b", &["root"][..]),
        ("diamond_top", &["diamond_a", "diamond_b"][..]),
        ("missing_dep", &["does_not_exist"][..]),
        ("self_cycle", &["self_cycle"][..]),
        ("cycle_a", &["cycle_b"][..]),
        ("cycle_b", &["cycle_a"][..]),
        ("after_cycle", &["cycle_a"][..]),
    ] {
        fixture.register(key, Value::Bool(true), requires);
    }
    fixture.app.update();

    assert!(fixture.read("root").enabled);
    assert!(fixture.read("mid").enabled);
    assert!(fixture.read("leaf").enabled);
    assert!(fixture.read("diamond_top").enabled);

    assert!(!fixture.read("missing_dep").enabled);
    assert!(!fixture.read("self_cycle").enabled);
    assert!(!fixture.read("cycle_a").enabled);
    assert!(!fixture.read("cycle_b").enabled);
    assert!(!fixture.read("after_cycle").enabled);
    assert_eq!(fixture.read("cycle_a").value, Some(Value::Bool(false)));

    fixture.set_local("root", Value::Bool(false));

    assert!(!fixture.read("root").enabled);
    assert!(!fixture.read("mid").enabled);
    assert!(!fixture.read("leaf").enabled);
    assert!(!fixture.read("diamond_top").enabled);
}

#[test]
fn cloud_targeting_and_sha256_rollout_bucketing_are_deterministic_and_monotonic() {
    let mut fixture = FlagFixture::new();
    fixture.register("ai.streaming", Value::Bool(false), &[]);
    fixture.register("exp.rollout", Value::Bool(false), &[]);

    fixture.apply_snapshot(
        2,
        BTreeMap::from([(
            "ai.streaming".to_string(),
            CloudFlagRule {
                default_value: Some(Value::Bool(false)),
                default_variant: Some("control".to_string()),
                targeting: vec![
                    TargetingRule {
                        conditions: vec![
                            AttributeCondition {
                                attribute: CONTEXT_PLAN.to_string(),
                                operator: MatchOperator::In,
                                values: vec!["pro".to_string(), "enterprise".to_string()],
                            },
                            AttributeCondition {
                                attribute: CONTEXT_ACCOUNT_ID.to_string(),
                                operator: MatchOperator::StartsWith,
                                values: vec!["acct_".to_string()],
                            },
                        ],
                        value: Value::Bool(true),
                        variant: Some("pro-stream".to_string()),
                        rollout: None,
                    },
                    TargetingRule {
                        conditions: vec![AttributeCondition {
                            attribute: "email".to_string(),
                            operator: MatchOperator::EndsWith,
                            values: vec!["@vmux.ai".to_string()],
                        }],
                        value: Value::Bool(true),
                        variant: Some("staff".to_string()),
                        rollout: None,
                    },
                ],
                rollout: None,
            },
        )]),
    );

    let context_defaults = fixture.context();
    assert_eq!(
        context_defaults
            .attributes
            .get(CONTEXT_OS)
            .map(String::as_str),
        Some(std::env::consts::OS)
    );
    assert_eq!(
        context_defaults
            .attributes
            .get(CONTEXT_ARCH)
            .map(String::as_str),
        Some(std::env::consts::ARCH)
    );

    assert!(!fixture.read("ai.streaming").enabled);

    fixture.update_context(|ctx| {
        ctx.attributes
            .insert(CONTEXT_PLAN.to_string(), "pro".to_string());
        ctx.attributes
            .insert(CONTEXT_ACCOUNT_ID.to_string(), "acct_42".to_string());
    });

    let targeted = fixture.read("ai.streaming");
    assert!(targeted.enabled);
    assert_eq!(targeted.variant.as_deref(), Some("pro-stream"));

    let mut enabled_at_25 = Vec::new();
    let mut enabled_at_50 = 0usize;
    for pct in [0u8, 25, 50, 100] {
        fixture.apply_snapshot(
            u64::from(pct) + 10,
            BTreeMap::from([(
                "exp.rollout".to_string(),
                CloudFlagRule {
                    default_value: Some(Value::Bool(false)),
                    default_variant: Some("off".to_string()),
                    targeting: Vec::new(),
                    rollout: Some(RolloutRule {
                        percentage: pct,
                        bucket_by: String::new(),
                        salt: "release-2026".to_string(),
                        value: Value::Bool(true),
                        variant: Some("treatment".to_string()),
                    }),
                },
            )]),
        );

        let mut hits = 0usize;
        for id in 0..400 {
            let subject = format!("install-{id}");
            fixture.update_context(|ctx| {
                ctx.attributes.remove(CONTEXT_ACCOUNT_ID);
                ctx.attributes
                    .insert(CONTEXT_INSTALLATION_ID.to_string(), subject.clone());
            });
            let first = fixture.read("exp.rollout").enabled;
            fixture.app.update();
            let second = fixture.read("exp.rollout").enabled;
            assert_eq!(first, second, "rollout must be deterministic");
            if first {
                hits += 1;
                if pct == 25 {
                    enabled_at_25.push(subject);
                }
            }
        }
        match pct {
            0 => assert_eq!(hits, 0),
            50 => {
                enabled_at_50 = hits;
                assert!(
                    (140..=260).contains(&hits),
                    "expected ~50% of 400 subjects, got {hits}"
                );
            }
            100 => assert_eq!(hits, 400),
            _ => {}
        }
    }

    assert!(!enabled_at_25.is_empty());
    assert!(enabled_at_50 >= enabled_at_25.len());

    fixture
        .app
        .world_mut()
        .write_message(ApplyFlagSnapshotRequest::from(CloudSnapshot {
            revision: 999,
            rules: BTreeMap::from([(
                "exp.rollout".to_string(),
                CloudFlagRule {
                    default_value: Some(Value::Bool(false)),
                    default_variant: Some("off".to_string()),
                    targeting: Vec::new(),
                    rollout: Some(RolloutRule {
                        percentage: 50,
                        bucket_by: String::new(),
                        salt: "release-2026".to_string(),
                        value: Value::Bool(true),
                        variant: Some("treatment".to_string()),
                    }),
                },
            )]),
        }));
    for subject in &enabled_at_25 {
        fixture.update_context(|ctx| {
            ctx.attributes
                .insert(CONTEXT_INSTALLATION_ID.to_string(), subject.clone());
        });
        assert!(
            fixture.read("exp.rollout").enabled,
            "subject {subject} in 25% bucket must remain in 50% bucket"
        );
    }
}

#[test]
fn run_condition_and_change_and_exposure_notifications_work_end_to_end() {
    let mut fixture = FlagFixture::new();
    fixture.app.init_resource::<GatedCounter>().add_systems(
        Update,
        increment_gated.after(FlagSet::Evaluate).run_if(
            |index: Option<Res<Index>>, states: Query<&State>| {
                index
                    .as_deref()
                    .and_then(|index| index.0.get("ui.frost").copied())
                    .and_then(|entity| states.get(entity).ok())
                    .is_some_and(|state| state.enabled)
            },
        ),
    );

    fixture.register("ui.frost", Value::Bool(false), &[]);
    fixture.app.update();

    assert_eq!(fixture.app.assert_resource::<GatedCounter>().0, 0);
    assert!(fixture.observed_changes().is_empty());
    assert!(fixture.app.drain_messages::<ValueChanged>().is_empty());

    fixture.set_local("ui.frost", Value::Bool(true));

    assert_eq!(fixture.app.assert_resource::<GatedCounter>().0, 1);

    let expected_change = ValueChanged {
        key: Key::from("ui.frost"),
        previous: Value::Bool(false),
        current: Value::Bool(true),
        source: Source::Local,
    };
    assert_eq!(
        fixture.observed_changes(),
        slice::from_ref(&expected_change)
    );
    assert_eq!(
        fixture.app.drain_messages::<ValueChanged>(),
        vec![expected_change]
    );

    fixture.app.send(RecordFlagExposureRequest {
        key: Key::from("ui.frost"),
    });

    assert_eq!(fixture.app.assert_resource::<GatedCounter>().0, 2);
    assert_eq!(fixture.observed_changes().len(), 1);
    let expected_exposure = Exposure {
        key: Key::from("ui.frost"),
        variant: None,
        source: Source::Local,
    };
    assert_eq!(
        fixture.observed_exposures(),
        slice::from_ref(&expected_exposure)
    );
    assert_eq!(
        fixture.app.drain_messages::<Exposure>(),
        vec![expected_exposure]
    );

    fixture.clear_local("ui.frost");

    assert_eq!(fixture.app.assert_resource::<GatedCounter>().0, 2);
    assert_eq!(fixture.observed_changes().len(), 2);
}

#[test]
fn reregistering_existing_key_updates_definition_in_place() {
    let mut fixture = FlagFixture::new();

    fixture.register("feature.inline", Value::Bool(false), &[]);
    fixture.app.update();
    assert!(!fixture.read("feature.inline").enabled);

    fixture.register("feature.inline", Value::Bool(true), &[]);
    fixture.app.update();
    assert!(fixture.read("feature.inline").enabled);

    let world = fixture.app.world_mut();
    let count = world.query::<&Spec>().iter(world).count();
    assert_eq!(count, 1);
}

#[test]
fn schema_conversions_map_values_and_classes_consistently() {
    assert_eq!(FlagType::from(&Value::Bool(false)), FlagType::Boolean);
    assert_eq!(FlagType::from(&Value::Int(42)), FlagType::Integer);
    assert_eq!(
        FlagType::from(&Value::String("canary".into())),
        FlagType::String
    );
    assert_eq!(Kind::from(FlagClass::default()), Kind::Release);
    assert_eq!(Kind::from(FlagClass::Experiment), Kind::Experiment);
    assert_eq!(Kind::from(FlagClass::Operational), Kind::KillSwitch);
    assert_eq!(Kind::from(FlagClass::Config), Kind::Dev);
    assert_eq!(FlagLifecycle::default(), FlagLifecycle::Permanent);
    assert_eq!(FlagOfflinePolicy::default(), FlagOfflinePolicy::Default);
}
