#![cfg(feature = "ecs")]

use std::collections::BTreeMap;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_flag::{
    ApplyFlagSnapshotRequest, AttributeCondition, CONTEXT_ACCOUNT_ID, CONTEXT_ARCH,
    CONTEXT_INSTALLATION_ID, CONTEXT_OS, CONTEXT_PLAN, ClearLocalFlagOverrideRequest,
    CloudFlagRule, FlagChanged, FlagClass, FlagCloudSnapshot, FlagContext, FlagDefinition,
    FlagEnvOverrides, FlagExposure, FlagKey, FlagKind, FlagLifecycle, FlagOfflinePolicy,
    FlagPlugin, FlagSet, FlagSource, FlagType, FlagValue, Flags, MatchOperator,
    RecordFlagExposureRequest, RegisterFlagRequest, RolloutRule, SetLocalFlagOverrideRequest,
    TargetingRule,
};
use vmux_test::TestDriver;

#[derive(Resource, Default)]
struct ObservedChanges(Vec<FlagChanged>);

#[derive(Resource, Default)]
struct ObservedExposures(Vec<FlagExposure>);

#[derive(Resource, Default)]
struct GatedCounter(u32);

#[derive(Resource, Default)]
struct SnapshotRead {
    enabled: bool,
    value: Option<FlagValue>,
    source: Option<FlagSource>,
    variant: Option<String>,
}

fn definition(key: &str, default: FlagValue, requires: &[&str]) -> FlagDefinition {
    FlagDefinition {
        key: FlagKey::from(key),
        kind: FlagKind::Release,
        default,
        owner: "platform".to_string(),
        description: format!("flag {key}"),
        requires: requires.iter().map(|entry| (*entry).to_string()).collect(),
    }
}

fn read_flag(app: &mut App, key: &str) -> SnapshotRead {
    let target = key.to_string();
    app.world_mut()
        .run_system_once(move |flags: Flags| SnapshotRead {
            enabled: flags.enabled(&target),
            value: flags.value(&target).cloned(),
            source: flags.source(&target),
            variant: flags.variant(&target).map(str::to_string),
        })
        .expect("read flag")
}

fn increment_gated(mut counter: ResMut<GatedCounter>) {
    counter.0 += 1;
}

fn observe_change(trigger: On<FlagChanged>, mut log: ResMut<ObservedChanges>) {
    log.0.push(trigger.event().clone());
}

fn observe_exposure(trigger: On<FlagExposure>, mut log: ResMut<ObservedExposures>) {
    log.0.push(trigger.event().clone());
}

#[test]
fn env_override_parsing_supports_typed_values_and_rejects_malformed_entries() {
    let parsed = FlagEnvOverrides::try_from(
        "a=1, b=0, c=true, d=false, e=on, f=off, g=yes, h=no, limit=42, neg=-7, mode=frost, literal=\"true\", empty=",
    )
    .expect("parse valid VMUX_FLAG string");

    assert_eq!(parsed.0.get("a"), Some(&FlagValue::Bool(true)));
    assert_eq!(parsed.0.get("b"), Some(&FlagValue::Bool(false)));
    assert_eq!(parsed.0.get("c"), Some(&FlagValue::Bool(true)));
    assert_eq!(parsed.0.get("d"), Some(&FlagValue::Bool(false)));
    assert_eq!(parsed.0.get("e"), Some(&FlagValue::Bool(true)));
    assert_eq!(parsed.0.get("f"), Some(&FlagValue::Bool(false)));
    assert_eq!(parsed.0.get("g"), Some(&FlagValue::Bool(true)));
    assert_eq!(parsed.0.get("h"), Some(&FlagValue::Bool(false)));
    assert_eq!(parsed.0.get("limit"), Some(&FlagValue::Int(42)));
    assert_eq!(parsed.0.get("neg"), Some(&FlagValue::Int(-7)));
    assert_eq!(
        parsed.0.get("mode"),
        Some(&FlagValue::String("frost".to_string()))
    );
    assert_eq!(
        parsed.0.get("literal"),
        Some(&FlagValue::String("true".to_string()))
    );
    assert_eq!(
        parsed.0.get("empty"),
        Some(&FlagValue::String(String::new()))
    );

    let blank = FlagEnvOverrides::try_from("  , , ").expect("parse blank VMUX_FLAG");
    assert!(blank.0.is_empty());

    assert!(FlagEnvOverrides::try_from("missing_equals").is_err());
    assert!(FlagEnvOverrides::try_from("=1").is_err());
    assert!(FlagEnvOverrides::try_from("bad key=1").is_err());
}

#[test]
fn precedence_enforces_env_over_local_over_cloud_over_default() {
    let mut app = App::new();
    app.add_plugins(FlagPlugin);

    app.world_mut()
        .write_message(RegisterFlagRequest::from(definition(
            "feature.search",
            FlagValue::Bool(false),
            &[],
        )));
    app.update();

    let initial = read_flag(&mut app, "feature.search");
    assert!(!initial.enabled);
    assert_eq!(initial.value, Some(FlagValue::Bool(false)));
    assert_eq!(initial.source, Some(FlagSource::Default));

    let mut rules = BTreeMap::new();
    rules.insert(
        "feature.search".to_string(),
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

    let from_cloud = read_flag(&mut app, "feature.search");
    assert!(from_cloud.enabled);
    assert_eq!(from_cloud.source, Some(FlagSource::Cloud));
    assert_eq!(from_cloud.variant.as_deref(), Some("cloud-v1"));

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: FlagKey::from("feature.search"),
        value: FlagValue::Bool(false),
    });
    app.update();

    let from_local = read_flag(&mut app, "feature.search");
    assert!(!from_local.enabled);
    assert_eq!(from_local.source, Some(FlagSource::Local));

    let world = app.world_mut();
    world
        .query::<&mut FlagEnvOverrides>()
        .single_mut(world)
        .unwrap()
        .0
        .insert("feature.search".to_string(), FlagValue::Bool(true));
    app.update();

    let from_env = read_flag(&mut app, "feature.search");
    assert!(from_env.enabled);
    assert_eq!(from_env.source, Some(FlagSource::Env));

    let world = app.world_mut();
    world
        .query::<&mut FlagEnvOverrides>()
        .single_mut(world)
        .unwrap()
        .0
        .remove("feature.search");
    app.update();
    assert_eq!(
        read_flag(&mut app, "feature.search").source,
        Some(FlagSource::Local)
    );

    app.world_mut()
        .write_message(ClearLocalFlagOverrideRequest {
            key: FlagKey::from("feature.search"),
        });
    app.update();
    assert_eq!(
        read_flag(&mut app, "feature.search").source,
        Some(FlagSource::Cloud)
    );
    assert!(read_flag(&mut app, "feature.search").enabled);
}

#[test]
fn prerequisites_cascade_disable_and_break_cycles_safely() {
    let mut app = App::new();
    app.add_plugins(FlagPlugin);

    for def in [
        definition("root", FlagValue::Bool(true), &[]),
        definition("mid", FlagValue::Bool(true), &["root"]),
        definition("leaf", FlagValue::Bool(true), &["mid"]),
        definition("diamond_a", FlagValue::Bool(true), &["root"]),
        definition("diamond_b", FlagValue::Bool(true), &["root"]),
        definition(
            "diamond_top",
            FlagValue::Bool(true),
            &["diamond_a", "diamond_b"],
        ),
        definition("missing_dep", FlagValue::Bool(true), &["does_not_exist"]),
        definition("self_cycle", FlagValue::Bool(true), &["self_cycle"]),
        definition("cycle_a", FlagValue::Bool(true), &["cycle_b"]),
        definition("cycle_b", FlagValue::Bool(true), &["cycle_a"]),
        definition("after_cycle", FlagValue::Bool(true), &["cycle_a"]),
    ] {
        app.world_mut()
            .write_message(RegisterFlagRequest::from(def));
    }
    app.update();

    assert!(read_flag(&mut app, "root").enabled);
    assert!(read_flag(&mut app, "mid").enabled);
    assert!(read_flag(&mut app, "leaf").enabled);
    assert!(read_flag(&mut app, "diamond_top").enabled);

    assert!(!read_flag(&mut app, "missing_dep").enabled);
    assert!(!read_flag(&mut app, "self_cycle").enabled);
    assert!(!read_flag(&mut app, "cycle_a").enabled);
    assert!(!read_flag(&mut app, "cycle_b").enabled);
    assert!(!read_flag(&mut app, "after_cycle").enabled);
    assert_eq!(
        read_flag(&mut app, "cycle_a").value,
        Some(FlagValue::Bool(false))
    );

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: FlagKey::from("root"),
        value: FlagValue::Bool(false),
    });
    app.update();

    assert!(!read_flag(&mut app, "root").enabled);
    assert!(!read_flag(&mut app, "mid").enabled);
    assert!(!read_flag(&mut app, "leaf").enabled);
    assert!(!read_flag(&mut app, "diamond_top").enabled);
}

#[test]
fn cloud_targeting_and_sha256_rollout_bucketing_are_deterministic_and_monotonic() {
    let mut app = App::new();
    app.add_plugins(FlagPlugin);
    app.world_mut()
        .write_message(RegisterFlagRequest::from(definition(
            "ai.streaming",
            FlagValue::Bool(false),
            &[],
        )));
    app.world_mut()
        .write_message(RegisterFlagRequest::from(definition(
            "exp.rollout",
            FlagValue::Bool(false),
            &[],
        )));

    let mut rules = BTreeMap::new();
    rules.insert(
        "ai.streaming".to_string(),
        CloudFlagRule {
            default_value: Some(FlagValue::Bool(false)),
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
                    value: FlagValue::Bool(true),
                    variant: Some("pro-stream".to_string()),
                    rollout: None,
                },
                TargetingRule {
                    conditions: vec![AttributeCondition {
                        attribute: "email".to_string(),
                        operator: MatchOperator::EndsWith,
                        values: vec!["@vmux.ai".to_string()],
                    }],
                    value: FlagValue::Bool(true),
                    variant: Some("staff".to_string()),
                    rollout: None,
                },
            ],
            rollout: None,
        },
    );
    app.world_mut()
        .write_message(ApplyFlagSnapshotRequest::from(FlagCloudSnapshot {
            revision: 2,
            rules,
        }));
    app.update();

    let world = app.world_mut();
    let context_defaults = world.query::<&FlagContext>().single(world).unwrap().clone();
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

    assert!(!read_flag(&mut app, "ai.streaming").enabled);

    {
        let world = app.world_mut();
        let mut ctx = world.query::<&mut FlagContext>().single_mut(world).unwrap();
        ctx.attributes
            .insert(CONTEXT_PLAN.to_string(), "pro".to_string());
        ctx.attributes
            .insert(CONTEXT_ACCOUNT_ID.to_string(), "acct_42".to_string());
    }
    app.update();

    let targeted = read_flag(&mut app, "ai.streaming");
    assert!(targeted.enabled);
    assert_eq!(targeted.variant.as_deref(), Some("pro-stream"));

    let mut enabled_at_25 = Vec::new();
    let mut enabled_at_50 = 0usize;
    for pct in [0u8, 25, 50, 100] {
        let mut rollout_rules = BTreeMap::new();
        rollout_rules.insert(
            "exp.rollout".to_string(),
            CloudFlagRule {
                default_value: Some(FlagValue::Bool(false)),
                default_variant: Some("off".to_string()),
                targeting: Vec::new(),
                rollout: Some(RolloutRule {
                    percentage: pct,
                    bucket_by: String::new(),
                    salt: "release-2026".to_string(),
                    value: FlagValue::Bool(true),
                    variant: Some("treatment".to_string()),
                }),
            },
        );
        app.world_mut()
            .write_message(ApplyFlagSnapshotRequest::from(FlagCloudSnapshot {
                revision: u64::from(pct) + 10,
                rules: rollout_rules,
            }));
        app.update();

        let mut hits = 0usize;
        for id in 0..400 {
            let subject = format!("install-{id}");
            {
                let world = app.world_mut();
                let mut ctx = world.query::<&mut FlagContext>().single_mut(world).unwrap();
                ctx.attributes.remove(CONTEXT_ACCOUNT_ID);
                ctx.attributes
                    .insert(CONTEXT_INSTALLATION_ID.to_string(), subject.clone());
            }
            app.update();
            let first = read_flag(&mut app, "exp.rollout").enabled;
            app.update();
            let second = read_flag(&mut app, "exp.rollout").enabled;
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

    let mut rules_50 = BTreeMap::new();
    rules_50.insert(
        "exp.rollout".to_string(),
        CloudFlagRule {
            default_value: Some(FlagValue::Bool(false)),
            default_variant: Some("off".to_string()),
            targeting: Vec::new(),
            rollout: Some(RolloutRule {
                percentage: 50,
                bucket_by: String::new(),
                salt: "release-2026".to_string(),
                value: FlagValue::Bool(true),
                variant: Some("treatment".to_string()),
            }),
        },
    );
    app.world_mut()
        .write_message(ApplyFlagSnapshotRequest::from(FlagCloudSnapshot {
            revision: 999,
            rules: rules_50,
        }));
    for subject in &enabled_at_25 {
        let world = app.world_mut();
        world
            .query::<&mut FlagContext>()
            .single_mut(world)
            .unwrap()
            .attributes
            .insert(CONTEXT_INSTALLATION_ID.to_string(), subject.clone());
        app.update();
        assert!(
            read_flag(&mut app, "exp.rollout").enabled,
            "subject {subject} in 25% bucket must remain in 50% bucket"
        );
    }
}

#[test]
fn run_condition_and_change_and_exposure_notifications_work_end_to_end() {
    let mut app = App::new();
    app.init_resource::<ObservedChanges>()
        .init_resource::<ObservedExposures>()
        .init_resource::<GatedCounter>()
        .add_plugins(FlagPlugin)
        .add_observer(observe_change)
        .add_observer(observe_exposure)
        .add_systems(
            Update,
            increment_gated
                .after(FlagSet::Evaluate)
                .run_if(Flags::when_enabled("ui.frost")),
        );

    app.world_mut()
        .write_message(RegisterFlagRequest::from(definition(
            "ui.frost",
            FlagValue::Bool(false),
            &[],
        )));
    app.update();

    assert_eq!(app.world().resource::<GatedCounter>().0, 0);
    assert!(app.world().resource::<ObservedChanges>().0.is_empty());
    assert!(
        TestDriver(&mut app)
            .drain_messages::<FlagChanged>()
            .is_empty()
    );

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: FlagKey::from("ui.frost"),
        value: FlagValue::Bool(true),
    });
    app.update();

    assert_eq!(app.world().resource::<GatedCounter>().0, 1);

    let expected_change = FlagChanged {
        key: FlagKey::from("ui.frost"),
        previous: FlagValue::Bool(false),
        current: FlagValue::Bool(true),
        source: FlagSource::Local,
    };
    assert_eq!(
        app.world().resource::<ObservedChanges>().0,
        vec![expected_change.clone()]
    );
    assert_eq!(
        TestDriver(&mut app).drain_messages::<FlagChanged>(),
        vec![expected_change]
    );

    app.world_mut().write_message(RecordFlagExposureRequest {
        key: FlagKey::from("ui.frost"),
    });
    app.update();

    assert_eq!(app.world().resource::<GatedCounter>().0, 2);
    assert_eq!(app.world().resource::<ObservedChanges>().0.len(), 1);
    let expected_exposure = FlagExposure {
        key: FlagKey::from("ui.frost"),
        variant: None,
        source: FlagSource::Local,
    };
    assert_eq!(
        app.world().resource::<ObservedExposures>().0,
        vec![expected_exposure.clone()]
    );
    assert_eq!(
        TestDriver(&mut app).drain_messages::<FlagExposure>(),
        vec![expected_exposure]
    );

    app.world_mut()
        .write_message(ClearLocalFlagOverrideRequest {
            key: FlagKey::from("ui.frost"),
        });
    app.update();

    assert_eq!(app.world().resource::<GatedCounter>().0, 2);
    assert_eq!(app.world().resource::<ObservedChanges>().0.len(), 2);
}

#[test]
fn reregistering_existing_key_updates_definition_in_place() {
    let mut app = App::new();
    app.add_plugins(FlagPlugin);

    app.world_mut()
        .write_message(RegisterFlagRequest::from(definition(
            "feature.inline",
            FlagValue::Bool(false),
            &[],
        )));
    app.update();
    assert!(!read_flag(&mut app, "feature.inline").enabled);

    app.world_mut()
        .write_message(RegisterFlagRequest::from(definition(
            "feature.inline",
            FlagValue::Bool(true),
            &[],
        )));
    app.update();
    assert!(read_flag(&mut app, "feature.inline").enabled);

    let count = app
        .world_mut()
        .query::<&FlagDefinition>()
        .iter(app.world())
        .count();
    assert_eq!(count, 1);
}

#[test]
fn schema_conversions_map_values_and_classes_consistently() {
    assert_eq!(FlagType::from(&FlagValue::Bool(false)), FlagType::Boolean);
    assert_eq!(FlagType::from(&FlagValue::Int(42)), FlagType::Integer);
    assert_eq!(
        FlagType::from(&FlagValue::String("canary".into())),
        FlagType::String
    );
    assert_eq!(FlagKind::from(FlagClass::default()), FlagKind::Release);
    assert_eq!(FlagKind::from(FlagClass::Experiment), FlagKind::Experiment);
    assert_eq!(FlagKind::from(FlagClass::Operational), FlagKind::KillSwitch);
    assert_eq!(FlagKind::from(FlagClass::Config), FlagKind::Dev);
    assert_eq!(FlagLifecycle::default(), FlagLifecycle::Permanent);
    assert_eq!(FlagOfflinePolicy::default(), FlagOfflinePolicy::Default);
}
