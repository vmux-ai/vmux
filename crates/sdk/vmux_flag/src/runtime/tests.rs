use super::*;
use crate::flag::{
    Attribute, Class, Condition, Declaration, Lifecycle, Operator, RetentionStatus, Rule, Subject,
    SubjectKind, ValueType,
};

fn fixture_declarations() -> Vec<Declaration> {
    vec![
        Declaration {
            key: "account.cloud".into(),
            value_type: ValueType::Boolean,
            class: Class::Release,
            default: Value::Boolean(false),
            owner: String::new(),
            description: String::new(),
            requires: Vec::new(),
            expiry: None,
            lifecycle: Lifecycle::Permanent,
            offline: OfflinePolicy::Default,
        },
        Declaration {
            key: "remote.live".into(),
            value_type: ValueType::Boolean,
            class: Class::Release,
            default: Value::Boolean(true),
            owner: "vmux".into(),
            description: String::new(),
            requires: Vec::new(),
            expiry: Some("2027-06-01T00:00:00Z".into()),
            lifecycle: Lifecycle::Temporary,
            offline: OfflinePolicy::RetainOff,
        },
        Declaration {
            key: "typed.string".into(),
            value_type: ValueType::String,
            class: Class::Config,
            default: Value::String("default".into()),
            owner: String::new(),
            description: String::new(),
            requires: Vec::new(),
            expiry: None,
            lifecycle: Lifecycle::Permanent,
            offline: OfflinePolicy::Default,
        },
        Declaration {
            key: "typed.integer".into(),
            value_type: ValueType::Integer,
            class: Class::Config,
            default: Value::Integer(0),
            owner: String::new(),
            description: String::new(),
            requires: Vec::new(),
            expiry: None,
            lifecycle: Lifecycle::Permanent,
            offline: OfflinePolicy::Default,
        },
        Declaration {
            key: "typed.float".into(),
            value_type: ValueType::Float,
            class: Class::Config,
            default: Value::Float(0.0),
            owner: String::new(),
            description: String::new(),
            requires: Vec::new(),
            expiry: None,
            lifecycle: Lifecycle::Permanent,
            offline: OfflinePolicy::Default,
        },
        Declaration {
            key: "typed.json".into(),
            value_type: ValueType::Json,
            class: Class::Config,
            default: Value::Json(serde_json::json!({})),
            owner: String::new(),
            description: String::new(),
            requires: Vec::new(),
            expiry: None,
            lifecycle: Lifecycle::Permanent,
            offline: OfflinePolicy::Default,
        },
    ]
}

struct Fixture {
    app: App,
    provider: Entity,
    flag: Entity,
    source: Entity,
    scope: Entity,
    declarations: Vec<Declaration>,
}

impl Fixture {
    fn bind(&mut self, index: usize, scope: Entity) -> Entity {
        self.app
            .world_mut()
            .spawn((
                Definition {
                    source: self.source,
                    index,
                    scope,
                },
                Name::new(self.declarations[index].key.clone()),
                ChildOf(self.provider),
            ))
            .id()
    }
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins(RuntimePlugin);
        let declarations = fixture_declarations();
        let source = app
            .world_mut()
            .spawn(FlagDeclarations(declarations.clone()))
            .id();
        let scope = app
            .world_mut()
            .spawn((
                Name::new("Installation flags"),
                Context {
                    generation: 0,
                    subject: Subject {
                        kind: SubjectKind::Installation,
                        key: "device-a".into(),
                    },
                    attributes: BTreeMap::new(),
                },
            ))
            .id();
        let provider = app
            .world_mut()
            .spawn(ProviderBundle::from("production"))
            .id();
        let flag = app
            .world_mut()
            .spawn((
                Definition {
                    source,
                    index: 0,
                    scope,
                },
                Name::new(declarations[0].key.clone()),
                ChildOf(provider),
            ))
            .id();
        app.world_mut().write_message(Tick(1000));
        app.update();
        Self {
            app,
            provider,
            flag,
            source,
            scope,
            declarations,
        }
    }

    fn receive(&mut self, revision: u64, enabled: bool) {
        self.app.world_mut().write_message(Receive {
            receipt: None,
            provider: self.provider,
            generation: 0,
            document: Document {
                schema_version: 1,
                environment: "production".into(),
                revision,
                issued_at: 1000,
                valid_until: 1100,
                flags: BTreeMap::from([("account.cloud".into(), Configuration::from(enabled))]),
            },
            source: Source::Cloud,
        });
    }

    fn enabled(&self) -> bool {
        self.app.world().get::<Current>(self.flag).unwrap().0
    }
}

#[test]
fn canonical_declarations_publish_all_five_typed_decisions() {
    let mut fixture = Fixture::new();
    let string = fixture.bind(2, fixture.scope);
    let integer = fixture.bind(3, fixture.scope);
    let float = fixture.bind(4, fixture.scope);
    let json = fixture.bind(5, fixture.scope);
    let structured = serde_json::json!({"items":[true,"value",1]});
    let mut flags = BTreeMap::new();
    for (key, value) in [
        ("account.cloud", Value::Boolean(true)),
        ("typed.string", Value::String("selected".into())),
        ("typed.integer", Value::Integer(i64::MAX)),
        ("typed.float", Value::Float(1.25)),
        ("typed.json", Value::Json(structured.clone())),
    ] {
        flags.insert(
            key.into(),
            Configuration {
                value,
                variant: Some("selected".into()),
                rules: Vec::new(),
                experiment_generation: None,
            },
        );
    }
    fixture.app.world_mut().write_message(Receive {
        receipt: None,
        provider: fixture.provider,
        generation: 0,
        source: Source::Cloud,
        document: Document {
            schema_version: 2,
            environment: "production".into(),
            revision: 8,
            issued_at: 1000,
            valid_until: 1100,
            flags,
        },
    });
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<Decision<bool>>(fixture.flag)
            .unwrap()
            .value
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<String>>(string)
            .unwrap()
            .value,
        "selected"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<i64>>(integer)
            .unwrap()
            .value,
        i64::MAX
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<f64>>(float)
            .unwrap()
            .value,
        1.25
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<serde_json::Value>>(json)
            .unwrap()
            .value,
        structured
    );
    fixture.app.world_mut().write_message(Tick(1100));
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<String>>(string)
            .unwrap()
            .value,
        "default"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<i64>>(integer)
            .unwrap()
            .value,
        0
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<f64>>(float)
            .unwrap()
            .value,
        0.0
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<serde_json::Value>>(json)
            .unwrap()
            .value,
        serde_json::json!({})
    );
}

#[test]
fn one_provider_evaluates_distinct_scopes_and_reacts_to_only_the_changed_context() {
    let mut fixture = Fixture::new();
    fixture
        .app
        .world_mut()
        .get_mut::<Context>(fixture.scope)
        .unwrap()
        .attributes
        .insert(Attribute::Platform, Value::String("macos".into()));
    let first = fixture.bind(2, fixture.scope);
    let scope = fixture
        .app
        .world_mut()
        .spawn((
            Name::new("Other scope"),
            Context {
                generation: 0,
                subject: Subject {
                    kind: SubjectKind::Installation,
                    key: "device-b".into(),
                },
                attributes: BTreeMap::from([(Attribute::Platform, Value::String("linux".into()))]),
            },
        ))
        .id();
    let second = fixture.bind(2, scope);
    let configuration = Configuration {
        value: Value::String("fallback".into()),
        variant: None,
        experiment_generation: None,
        rules: vec![Rule {
            conditions: vec![Condition {
                attribute: Attribute::Platform,
                operator: Operator::Equal,
                values: vec![Value::String("macos".into())],
            }],
            rollout: None,
            value: Value::String("mac".into()),
            variant: Some("mac".into()),
        }],
    };
    fixture.app.world_mut().write_message(Receive {
        receipt: None,
        provider: fixture.provider,
        generation: 0,
        source: Source::Cloud,
        document: Document {
            schema_version: 2,
            environment: "production".into(),
            revision: 2,
            issued_at: 1000,
            valid_until: 1100,
            flags: BTreeMap::from([("typed.string".into(), configuration)]),
        },
    });
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<String>>(first)
            .unwrap()
            .value,
        "mac"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<String>>(second)
            .unwrap()
            .value,
        "fallback"
    );
    {
        let mut context = fixture.app.world_mut().get_mut::<Context>(scope).unwrap();
        context.generation += 1;
        context
            .attributes
            .insert(Attribute::Platform, Value::String("macos".into()));
    }
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<String>>(second)
            .unwrap()
            .value,
        "mac"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<String>>(second)
            .unwrap()
            .details
            .context_generation,
        1
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Decision<String>>(first)
            .unwrap()
            .details
            .context_generation,
        0
    );
}

#[test]
fn a_retention_scope_blocks_default_on_until_restore_and_rejects_enable_override() {
    let mut fixture = Fixture::new();
    let world = fixture.app.world_mut();
    *world
        .query::<&mut OverridePolicy>()
        .single_mut(world)
        .unwrap() = OverridePolicy::DEVELOPMENT;
    let live = fixture.bind(1, fixture.scope);
    fixture.app.update();
    assert!(
        !fixture
            .app
            .world()
            .get::<Decision<bool>>(live)
            .unwrap()
            .value
    );
    fixture
        .app
        .world_mut()
        .entity_mut(live)
        .insert(Retention::ABSENT);
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<Decision<bool>>(live)
            .unwrap()
            .value
    );
    fixture.app.world_mut().entity_mut(live).insert((
        Retention {
            status: RetentionStatus::Off,
            revision: Some(7),
        },
        DevelopmentOverride(Value::Boolean(true)),
    ));
    fixture.app.update();
    assert!(
        !fixture
            .app
            .world()
            .get::<Decision<bool>>(live)
            .unwrap()
            .value
    );
    fixture
        .app
        .world_mut()
        .entity_mut(live)
        .insert(Retention::FAILED);
    fixture.app.update();
    assert!(
        !fixture
            .app
            .world()
            .get::<Decision<bool>>(live)
            .unwrap()
            .value
    );
}

#[test]
fn removing_a_scope_or_declaration_removes_stale_typed_admission() {
    for source in [false, true] {
        let mut fixture = Fixture::new();
        fixture.receive(1, true);
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<Decision<bool>>(fixture.flag)
                .unwrap()
                .value
        );
        let removed = if source {
            fixture.source
        } else {
            fixture.scope
        };
        fixture.app.world_mut().despawn(removed);
        fixture.app.update();
        assert!(!fixture.enabled());
        assert!(
            fixture
                .app
                .world()
                .get::<Decision<bool>>(fixture.flag)
                .is_none()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<Decision<Value>>(fixture.flag)
                .is_none()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<EvaluationFailure>(fixture.flag)
                .is_some()
        );
    }
}

#[test]
fn application_policy_restricts_overrides_to_development_composition() {
    let mut fixture = Fixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.flag)
        .insert(DevelopmentOverride(Value::Boolean(true)));
    fixture.app.update();
    assert!(!fixture.enabled());
    let world = fixture.app.world_mut();
    *world
        .query::<&mut OverridePolicy>()
        .single_mut(world)
        .unwrap() = OverridePolicy::DEVELOPMENT;
    fixture.app.update();
    assert!(fixture.enabled());
    let world = fixture.app.world_mut();
    *world
        .query::<&mut OverridePolicy>()
        .single_mut(world)
        .unwrap() = OverridePolicy::default();
    fixture.app.update();
    assert!(!fixture.enabled());
}

#[test]
fn valid_cache_survives_refresh_failure_until_its_existing_expiry() {
    let mut fixture = Fixture::new();
    assert!(!fixture.enabled());
    fixture.receive(1, true);
    fixture.app.update();
    assert!(fixture.enabled());
    fixture.app.world_mut().write_message(RefreshFailed {
        provider: fixture.provider,
        generation: 0,
    });
    fixture.app.update();
    assert!(fixture.enabled());
    fixture.receive(1, true);
    fixture.app.update();
    assert!(fixture.enabled());
    fixture.app.world_mut().write_message(Tick(1100));
    fixture.app.update();
    assert!(!fixture.enabled());
}

#[test]
fn older_and_rewritten_revisions_cannot_reenable_a_disabled_flag() {
    let mut fixture = Fixture::new();
    fixture.receive(2, false);
    fixture.app.update();
    for revision in [1, 2] {
        fixture.receive(revision, true);
        fixture.app.update();
        assert!(!fixture.enabled());
    }
    fixture.receive(3, true);
    fixture.app.update();
    assert!(fixture.enabled());
}

#[test]
fn message_batch_chooses_the_newest_revision_and_keeps_one_source_per_key() {
    let mut fixture = Fixture::new();
    fixture.receive(1, true);
    fixture.receive(3, false);
    fixture.receive(2, true);
    fixture.app.update();
    assert!(!fixture.enabled());
    assert_eq!(
        fixture.app.world().get::<Revision>(fixture.flag).unwrap().0,
        3
    );
    let mut query = fixture.app.world_mut().query::<&Published>();
    assert_eq!(query.iter(fixture.app.world()).count(), 1);
}

#[test]
fn changed_context_and_stale_failures_cannot_publish_old_results() {
    let mut fixture = Fixture::new();
    fixture.receive(1, true);
    fixture.app.update();
    fixture
        .app
        .world_mut()
        .get_mut::<Generation>(fixture.provider)
        .unwrap()
        .0 = 1;
    fixture.receive(2, true);
    fixture.app.update();
    assert!(!fixture.enabled());
    fixture.app.world_mut().write_message(Receive {
        receipt: None,
        provider: fixture.provider,
        generation: 1,
        document: Document {
            schema_version: 1,
            environment: "production".into(),
            revision: 2,
            issued_at: 1000,
            valid_until: 1100,
            flags: BTreeMap::from([("account.cloud".into(), Configuration::from(true))]),
        },
        source: Source::Cloud,
    });
    fixture.app.world_mut().write_message(RefreshFailed {
        provider: fixture.provider,
        generation: 0,
    });
    fixture.app.update();
    assert!(fixture.enabled());
}

#[test]
fn late_definitions_adopt_current_values_and_missing_keys_use_defaults() {
    let mut fixture = Fixture::new();
    fixture.receive(1, true);
    fixture.app.update();
    let late = fixture
        .app
        .world_mut()
        .spawn((
            Definition {
                source: fixture.source,
                index: 0,
                scope: fixture.scope,
            },
            Name::new(fixture.declarations[0].key.clone()),
            ChildOf(fixture.provider),
        ))
        .id();
    fixture.app.update();
    assert!(fixture.app.world().get::<Current>(late).unwrap().0);
    fixture.app.world_mut().write_message(Receive {
        receipt: None,
        provider: fixture.provider,
        generation: 0,
        document: Document {
            schema_version: 1,
            environment: "production".into(),
            revision: 2,
            issued_at: 1000,
            valid_until: 1100,
            flags: BTreeMap::new(),
        },
        source: Source::Cloud,
    });
    fixture.app.update();
    assert!(!fixture.enabled());
}

#[test]
fn invalid_namespace_does_not_replace_accepted_content() {
    let mut fixture = Fixture::new();
    fixture.receive(1, true);
    fixture.app.update();
    fixture.app.world_mut().write_message(Receive {
        receipt: None,
        provider: fixture.provider,
        generation: 0,
        document: Document {
            schema_version: 1,
            environment: "staging".into(),
            revision: 2,
            issued_at: 1000,
            valid_until: 1100,
            flags: BTreeMap::from([("account.cloud".into(), Configuration::from(true))]),
        },
        source: Source::Cloud,
    });
    fixture.app.update();
    assert!(fixture.enabled());
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Revision>(fixture.provider)
            .unwrap()
            .0,
        1
    );
    fixture.receive(1, true);
    fixture.app.update();
    assert!(fixture.enabled());
}

#[test]
fn same_frame_cache_restore_does_not_downgrade_equal_cloud_lease() {
    let mut fixture = Fixture::new();
    let receipt_entity = fixture.app.world_mut().spawn_empty().id();
    let document = Document {
        schema_version: 2,
        environment: "production".into(),
        revision: 3,
        issued_at: 1000,
        valid_until: 1200,
        flags: BTreeMap::from([("account.cloud".into(), Configuration::from(true))]),
    };
    fixture.app.world_mut().write_message(Receive {
        receipt: Some(receipt_entity),
        provider: fixture.provider,
        generation: 0,
        document: document.clone(),
        source: Source::Cloud,
    });
    fixture.app.world_mut().write_message(Receive {
        receipt: None,
        provider: fixture.provider,
        generation: 0,
        document,
        source: Source::Cache,
    });
    fixture.app.update();

    let lease = fixture.app.world().get::<Lease>(fixture.provider).unwrap();
    assert_eq!(lease.source, Source::Cloud);
    assert!(lease.available);
    let accepted = fixture
        .app
        .world()
        .resource::<Messages<SnapshotAccepted>>()
        .get_cursor()
        .read(fixture.app.world().resource::<Messages<SnapshotAccepted>>())
        .map(|event| (event.source, event.receipt))
        .collect::<Vec<_>>();
    assert_eq!(accepted, vec![(Source::Cloud, Some(receipt_entity))]);
}
