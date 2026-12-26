use std::collections::BTreeMap;

use super::*;
use crate::flag::{
    Attribute, Class, Condition, Lifecycle, Operator, Rollout, Rule, Subject, SubjectKind,
};

struct Fixture {
    declaration: Declaration,
    context: Context,
    snapshot: Snapshot,
}

trait DeclarationDecideExt {
    fn decide(
        &self,
        context: &Context,
        configuration: Option<&Configuration>,
        snapshot: Option<&Snapshot>,
        development_override: Option<&Value>,
        retention: Retention,
        now: u64,
    ) -> Result<Decision<Value>, FlagError>;
}

impl DeclarationDecideExt for Declaration {
    fn decide(
        &self,
        context: &Context,
        configuration: Option<&Configuration>,
        snapshot: Option<&Snapshot>,
        development_override: Option<&Value>,
        retention: Retention,
        now: u64,
    ) -> Result<Decision<Value>, FlagError> {
        Decision::try_from((
            self,
            context,
            configuration,
            snapshot,
            development_override,
            retention,
            now,
        ))
    }
}

impl Fixture {
    fn new(default: Value) -> Self {
        Self {
            declaration: Declaration {
                key: "example.flag".into(),
                value_type: default.value_type(),
                class: Class::Release,
                default,
                owner: "vmux".into(),
                description: String::new(),
                requires: Vec::new(),
                expiry: None,
                lifecycle: Lifecycle::Permanent,
                offline: OfflinePolicy::Default,
            },
            context: Context {
                generation: 7,
                subject: Subject {
                    kind: SubjectKind::Installation,
                    key: "device-a".into(),
                },
                attributes: BTreeMap::new(),
            },
            snapshot: Snapshot {
                environment: "development".into(),
                revision: 13,
                issued_at: 900,
                valid_until: 1200,
                source: Source::Cloud,
            },
        }
    }
}

#[test]
fn ordered_rules_skip_missing_context_and_select_the_first_matching_variant() {
    let mut fixture = Fixture::new(Value::String("bundled".into()));
    fixture
        .context
        .attributes
        .insert(Attribute::Account, Value::String("account-a".into()));
    fixture
        .context
        .attributes
        .insert(Attribute::Platform, Value::String("macos".into()));
    let configuration = Configuration {
        value: Value::String("fallback".into()),
        variant: Some("base".into()),
        rules: vec![
            Rule {
                conditions: vec![Condition {
                    attribute: Attribute::Account,
                    operator: Operator::Equal,
                    values: vec![Value::String("account-a".into())],
                }],
                rollout: None,
                value: Value::String("first".into()),
                variant: Some("first-variant".into()),
            },
            Rule {
                conditions: vec![Condition {
                    attribute: Attribute::Platform,
                    operator: Operator::OneOf,
                    values: vec![Value::String("linux".into()), Value::String("macos".into())],
                }],
                rollout: None,
                value: Value::String("second".into()),
                variant: Some("second-variant".into()),
            },
        ],
        experiment_generation: None,
    };
    for (remove, expected, reason) in [
        (None, "first", Reason::RuleMatch),
        (Some(Attribute::Account), "second", Reason::RuleMatch),
        (
            Some(Attribute::Platform),
            "fallback",
            Reason::MissingContext,
        ),
    ] {
        if let Some(remove) = remove {
            fixture.context.attributes.remove(&remove);
        }
        let decision = Decision::<String>::try_from(
            fixture
                .declaration
                .decide(
                    &fixture.context,
                    Some(&configuration),
                    Some(&fixture.snapshot),
                    None,
                    Retention::absent(),
                    1000,
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(decision.value, expected);
        assert_eq!(decision.details.reason, reason);
    }
}

#[test]
fn explicit_retirement_uses_the_final_default_without_clearing_a_retained_disable() {
    let mut fixture = Fixture::new(Value::Boolean(true));
    fixture.declaration.lifecycle = Lifecycle::Retired;
    fixture.declaration.expiry = Some("2027-06-01T00:00:00Z".into());
    let configuration = Configuration::boolean(false);
    let decision = fixture
        .declaration
        .decide(
            &fixture.context,
            Some(&configuration),
            Some(&fixture.snapshot),
            Some(&Value::Boolean(false)),
            Retention::absent(),
            1000,
        )
        .unwrap();
    assert_eq!(decision.value, Value::Boolean(true));
    assert_eq!(decision.details.reason, Reason::Retired);
    fixture.declaration.offline = OfflinePolicy::RetainOff;
    let retained = fixture
        .declaration
        .decide(
            &fixture.context,
            None,
            None,
            Some(&Value::Boolean(true)),
            Retention::off(9),
            1000,
        )
        .unwrap();
    assert_eq!(retained.value, Value::Boolean(false));
    assert_eq!(retained.details.reason, Reason::RetainedOff);
}

#[test]
fn version_and_numeric_rules_use_typed_context_without_coercion() {
    let mut fixture = Fixture::new(Value::Boolean(false));
    fixture
        .context
        .attributes
        .insert(Attribute::AppVersion, Value::String("1.12.0".into()));
    fixture
        .context
        .attributes
        .insert(Attribute::AppBuild, Value::Integer(10));
    let mut configuration = Configuration {
        value: Value::Boolean(false),
        variant: None,
        rules: vec![Rule {
            conditions: vec![
                Condition {
                    attribute: Attribute::AppVersion,
                    operator: Operator::SemverMatches,
                    values: vec![Value::String(">=1.10, <2".into())],
                },
                Condition {
                    attribute: Attribute::AppBuild,
                    operator: Operator::Greater,
                    values: vec![Value::Integer(9)],
                },
            ],
            rollout: Some(Rollout {
                salt: "stable".into(),
                percent: 10000,
            }),
            value: Value::Boolean(true),
            variant: Some("treatment".into()),
        }],
        experiment_generation: None,
    };
    let decision = Decision::<bool>::try_from(
        fixture
            .declaration
            .decide(
                &fixture.context,
                Some(&configuration),
                Some(&fixture.snapshot),
                None,
                Retention::absent(),
                1000,
            )
            .unwrap(),
    )
    .unwrap();
    assert!(decision.value);
    fixture
        .context
        .attributes
        .insert(Attribute::AppVersion, Value::String("1.9.0".into()));
    let decision = Decision::<bool>::try_from(
        fixture
            .declaration
            .decide(
                &fixture.context,
                Some(&configuration),
                Some(&fixture.snapshot),
                None,
                Retention::absent(),
                1000,
            )
            .unwrap(),
    )
    .unwrap();
    assert!(!decision.value);
    configuration.rules[0].conditions[1].values = vec![Value::String("9".into())];
    let decision = Decision::<bool>::try_from(
        fixture
            .declaration
            .decide(
                &fixture.context,
                Some(&configuration),
                Some(&fixture.snapshot),
                None,
                Retention::absent(),
                1000,
            )
            .unwrap(),
    )
    .unwrap();
    assert!(!decision.value);
    assert_eq!(decision.details.reason, Reason::TypeError);
}

#[test]
fn all_value_types_evaluate_and_cast_without_number_or_boolean_coercion() {
    for (default, published) in [
        (Value::Boolean(false), Value::Boolean(true)),
        (
            Value::String("default".into()),
            Value::String("selected".into()),
        ),
        (Value::Integer(0), Value::Integer(i64::MAX)),
        (Value::Float(0.0), Value::Float(1.25)),
        (
            Value::Json(serde_json::Value::Null),
            Value::Json(serde_json::json!({"nested":[1,true,"value"]})),
        ),
    ] {
        let fixture = Fixture::new(default);
        let configuration = Configuration {
            value: published.clone(),
            variant: Some("selected".into()),
            rules: Vec::new(),
            experiment_generation: None,
        };
        let decision = fixture
            .declaration
            .decide(
                &fixture.context,
                Some(&configuration),
                Some(&fixture.snapshot),
                None,
                Retention::absent(),
                1000,
            )
            .unwrap();
        assert_eq!(decision.value, published);
        assert_eq!(decision.details.source, Source::Cloud);
        match published {
            Value::Boolean(value) => {
                assert_eq!(Decision::<bool>::try_from(decision).unwrap().value, value)
            }
            Value::String(value) => {
                assert_eq!(Decision::<String>::try_from(decision).unwrap().value, value)
            }
            Value::Integer(value) => {
                assert_eq!(Decision::<i64>::try_from(decision).unwrap().value, value)
            }
            Value::Float(value) => {
                assert_eq!(Decision::<f64>::try_from(decision).unwrap().value, value)
            }
            Value::Json(value) => {
                assert_eq!(
                    Decision::<serde_json::Value>::try_from(decision)
                        .unwrap()
                        .value,
                    value
                )
            }
        }
    }
    let fixture = Fixture::new(Value::String("true".into()));
    let decision = fixture
        .declaration
        .decide(
            &fixture.context,
            None,
            None,
            None,
            Retention::absent(),
            1000,
        )
        .unwrap();
    assert!(Decision::<bool>::try_from(decision).is_err());
    let fixture = Fixture::new(Value::Float(1.0));
    let mut decision = fixture
        .declaration
        .decide(
            &fixture.context,
            None,
            None,
            None,
            Retention::absent(),
            1000,
        )
        .unwrap();
    assert!(Decision::<i64>::try_from(decision.clone()).is_err());
    decision.value = Value::Float(f64::INFINITY);
    assert_eq!(
        Decision::<f64>::try_from(decision),
        Err(CastError::non_finite())
    );
    let fixture = Fixture::new(Value::Integer(1));
    let decision = fixture
        .declaration
        .decide(
            &fixture.context,
            None,
            None,
            None,
            Retention::absent(),
            1000,
        )
        .unwrap();
    assert!(Decision::<f64>::try_from(decision).is_err());
}

#[test]
fn cache_expiry_and_override_keep_decision_source_and_captured_context() {
    let mut fixture = Fixture::new(Value::Boolean(true));
    fixture.snapshot.source = Source::Cache;
    let configuration = Configuration {
        value: Value::Boolean(false),
        variant: None,
        rules: Vec::new(),
        experiment_generation: None,
    };
    let cached = Decision::<bool>::try_from(
        fixture
            .declaration
            .decide(
                &fixture.context,
                Some(&configuration),
                Some(&fixture.snapshot),
                None,
                Retention::absent(),
                1000,
            )
            .unwrap(),
    )
    .unwrap();
    assert!(!cached.value);
    assert_eq!(cached.details.source, Source::Cache);
    let expired = Decision::<bool>::try_from(
        fixture
            .declaration
            .decide(
                &fixture.context,
                Some(&configuration),
                Some(&fixture.snapshot),
                None,
                Retention::absent(),
                1200,
            )
            .unwrap(),
    )
    .unwrap();
    assert!(expired.value);
    assert_eq!(expired.details.reason, Reason::ProviderUnavailable);
    let overridden = Decision::<bool>::try_from(
        fixture
            .declaration
            .decide(
                &fixture.context,
                Some(&configuration),
                Some(&fixture.snapshot),
                Some(&Value::Boolean(true)),
                Retention::absent(),
                1000,
            )
            .unwrap(),
    )
    .unwrap();
    assert!(overridden.value);
    assert_eq!(overridden.details.source, Source::Development);
    fixture.context.generation += 1;
    assert_eq!(cached.details.context_generation, 7);
    let invalid = Decision::<bool>::try_from(
        fixture
            .declaration
            .decide(
                &fixture.context,
                Some(&configuration),
                Some(&fixture.snapshot),
                Some(&Value::String("false".into())),
                Retention::absent(),
                1000,
            )
            .unwrap(),
    )
    .unwrap();
    assert!(invalid.value);
    assert_eq!(invalid.details.reason, Reason::TypeError);
    fixture.context.subject.key.clear();
    let disabled = Decision::<bool>::try_from(
        fixture
            .declaration
            .decide(
                &fixture.context,
                None,
                None,
                Some(&Value::Boolean(false)),
                Retention::absent(),
                1000,
            )
            .unwrap(),
    )
    .unwrap();
    assert!(!disabled.value);
    assert_eq!(disabled.details.source, Source::Development);
}

#[test]
fn unreadable_or_retained_off_blocks_defaults_overrides_and_expired_declarations() {
    let mut fixture = Fixture::new(Value::Boolean(true));
    fixture.declaration.offline = OfflinePolicy::RetainOff;
    fixture.declaration.lifecycle = Lifecycle::Temporary;
    fixture.declaration.expiry = Some("2020-01-01T00:00:00Z".into());
    let configuration = Configuration {
        value: Value::Boolean(true),
        variant: None,
        rules: Vec::new(),
        experiment_generation: None,
    };
    for retention in [
        Retention::restoring(),
        Retention::off(12),
        Retention::failed(),
    ] {
        for now in [1000, 1200] {
            for publication in [None, Some(&configuration)] {
                let decision = Decision::<bool>::try_from(
                    fixture
                        .declaration
                        .decide(
                            &fixture.context,
                            publication,
                            Some(&fixture.snapshot),
                            Some(&Value::Boolean(true)),
                            retention,
                            now,
                        )
                        .unwrap(),
                )
                .unwrap();
                assert!(!decision.value);
                assert_eq!(decision.details.source, Source::Retained);
            }
        }
    }
    let first_run = Decision::<bool>::try_from(
        fixture
            .declaration
            .decide(
                &fixture.context,
                None,
                None,
                None,
                Retention::absent(),
                1000,
            )
            .unwrap(),
    )
    .unwrap();
    assert!(first_run.value);
}
