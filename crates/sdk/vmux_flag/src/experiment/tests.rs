use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use super::*;
use crate::cache::{CachePlugin, Location, Store};
use crate::flag::{Context, Declaration, OfflinePolicy, Source, ValueType};
use crate::{EvaluationFailure, FlagDeclarations, Generation, Receive, Tick};

fn fixture_declarations() -> Vec<Declaration> {
    vec![
        Declaration {
            key: "experiment.navigation".into(),
            value_type: ValueType::String,
            class: Class::Experiment,
            default: Value::String("control".into()),
            owner: "Navigation".into(),
            description: String::new(),
            requires: Vec::new(),
            expiry: Some("2027-06-01T00:00:00Z".into()),
            lifecycle: Lifecycle::Temporary,
            offline: OfflinePolicy::Default,
        },
        Declaration {
            key: "remote.live".into(),
            value_type: ValueType::Boolean,
            class: Class::Release,
            default: Value::Boolean(true),
            owner: "Remote".into(),
            description: String::new(),
            requires: Vec::new(),
            expiry: Some("2027-06-01T00:00:00Z".into()),
            lifecycle: Lifecycle::Temporary,
            offline: OfflinePolicy::RetainOff,
        },
    ]
}

struct Fixture {
    app: App,
    provider: Entity,
    evaluation: Entity,
    scope: Entity,
    store: Entity,
    live: Entity,
    path: PathBuf,
}

impl Fixture {
    fn new(path: &Path) -> Self {
        let mut app = App::new();
        app.add_plugins((vmux_job::JobsPlugin, crate::RuntimePlugin, CachePlugin));
        let declarations = fixture_declarations();
        let source = app
            .world_mut()
            .spawn(FlagDeclarations(declarations.clone()))
            .id();
        let scope = app
            .world_mut()
            .spawn((
                Name::new("Installation"),
                Context::installation("installation-a"),
            ))
            .id();
        let store = app
            .world_mut()
            .spawn((Name::new("Cache"), Store, Location(path.into())))
            .id();
        let provider = app
            .world_mut()
            .spawn((
                crate::ProviderBundle::new("development"),
                Binding {
                    store,
                    identity: "account-a".into(),
                    installation: "installation-a".into(),
                },
            ))
            .id();
        let evaluation = app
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
        let live = app
            .world_mut()
            .spawn((
                Definition {
                    source,
                    index: 1,
                    scope,
                },
                Name::new(declarations[1].key.clone()),
                ChildOf(provider),
            ))
            .id();
        app.world_mut().write_message(Tick(1000));
        Self {
            app,
            provider,
            evaluation,
            scope,
            store,
            live,
            path: path.into(),
        }
    }

    fn receive(&mut self, revision: u64, generation: &str, value: &str) {
        self.app.update();
        let provider_generation = self.app.world().get::<Generation>(self.provider).unwrap().0;
        self.app.world_mut().write_message(Receive {
            receipt: None,
            provider: self.provider,
            generation: provider_generation,
            source: Source::Cloud,
            document: crate::snapshot::Document {
                schema_version: 2,
                environment: "development".into(),
                revision,
                issued_at: 1000,
                valid_until: 1100,
                flags: BTreeMap::from([(
                    "experiment.navigation".into(),
                    Configuration {
                        value: Value::String(value.into()),
                        variant: Some(value.into()),
                        rules: Vec::new(),
                        experiment_generation: Some(generation.into()),
                    },
                )]),
            },
        });
    }

    fn settle(&mut self, expected: &str, revision: u64) {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            let pending = self
                .app
                .world_mut()
                .query_filtered::<&ChildOf, With<vmux_ecs::Operation>>()
                .iter(self.app.world())
                .any(|parent| parent.parent() == self.store);
            let decision = self.app.world().get::<Decision<String>>(self.evaluation);
            let persisted = fs::read(&self.path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
            let cached = persisted
                .as_ref()
                .and_then(|value| value["snapshots"].as_array())
                .is_some_and(|snapshots| {
                    snapshots
                        .iter()
                        .any(|snapshot| snapshot["document"]["revision"] == revision)
                });
            if !pending
                && cached
                && decision.is_some_and(|decision| {
                    decision.value == expected
                        && decision.details.reason == Reason::StickyAssignment
                })
            {
                return;
            }
            assert!(
                Instant::now() < until,
                "expected {expected} at revision {revision}; decision={decision:?}; failure={:?}; persisted={persisted:?}",
                self.app
                    .world()
                    .get::<EvaluationFailure>(self.evaluation)
                    .map(|failure| failure.0.as_str()),
            );
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn exposures(&mut self) -> Vec<Exposure> {
        self.app
            .world_mut()
            .query::<&Exposure>()
            .iter(self.app.world())
            .cloned()
            .collect()
    }
}

#[test]
fn sticky_selection_survives_new_configuration_and_offline_restart_until_a_new_generation() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.json");
    let mut fixture = Fixture::new(&path);
    fixture.receive(1, "generation-a", "alpha");
    fixture.settle("alpha", 1);
    assert!(fixture.exposures().is_empty());
    fixture.receive(2, "generation-a", "beta");
    fixture.settle("alpha", 2);
    drop(fixture);
    let mut fixture = Fixture::new(&path);
    fixture.settle("alpha", 2);
    fixture.receive(3, "generation-b", "beta");
    fixture.settle("beta", 3);
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(saved["assignments"].as_array().unwrap().len(), 2);
    assert!(fixture.exposures().is_empty());
}

#[test]
fn exposure_requires_activation_and_deduplicates_the_same_activation_across_updates() {
    let directory = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(&directory.path().join("flags.json"));
    fixture.receive(1, "generation-a", "alpha");
    fixture.settle("alpha", 1);
    for _ in 0..2 {
        fixture.app.world_mut().write_message(Activate {
            evaluation: fixture.evaluation,
            activation: "open-navigation".into(),
            context_generation: 0,
        });
    }
    fixture.app.update();
    fixture.app.world_mut().write_message(Activate {
        evaluation: fixture.evaluation,
        activation: "open-navigation".into(),
        context_generation: 0,
    });
    fixture.app.update();
    let exposures = fixture.exposures();
    assert_eq!(exposures.len(), 1);
    assert_eq!(exposures[0].assignment.generation, "generation-a");
    fixture
        .app
        .world_mut()
        .get_mut::<Context>(fixture.scope)
        .unwrap()
        .generation += 1;
    fixture.app.world_mut().write_message(Activate {
        evaluation: fixture.evaluation,
        activation: "old-context".into(),
        context_generation: 0,
    });
    fixture.app.world_mut().run_schedule(Update);
    assert_eq!(fixture.exposures().len(), 1);
}

#[test]
fn assignment_capacity_preserves_live_retention_and_retirement_recovers_only_inactive_generations()
{
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.json");
    let mut fixture = Fixture::new(&path);
    let world = fixture.app.world_mut();
    *world
        .query::<&mut crate::cache::CacheLimits>()
        .single_mut(world)
        .unwrap() = crate::cache::CacheLimits {
        assignment_count: 1,
        assignment_bytes: 65536,
    };
    fixture.receive(1, "generation-a", "alpha");
    fixture.settle("alpha", 1);
    fixture.receive(2, "generation-b", "beta");
    let until = Instant::now() + Duration::from_secs(5);
    while fixture
        .app
        .world()
        .get::<crate::cache::AssignmentCapacity>(fixture.store)
        .is_none()
    {
        fixture.app.update();
        assert!(
            Instant::now() < until,
            "capacity refusal was not materialized"
        );
        thread::sleep(Duration::from_millis(1));
    }
    let generation = fixture
        .app
        .world()
        .get::<Generation>(fixture.provider)
        .unwrap()
        .0;
    fixture.app.world_mut().write_message(Receive {
        receipt: None,
        provider: fixture.provider,
        generation,
        source: Source::Cloud,
        document: crate::snapshot::Document {
            schema_version: 2,
            environment: "development".into(),
            revision: 3,
            issued_at: 1000,
            valid_until: 1100,
            flags: BTreeMap::from([
                ("remote.live".into(), Configuration::from(false)),
                (
                    "experiment.navigation".into(),
                    Configuration {
                        value: Value::String("beta".into()),
                        variant: Some("beta".into()),
                        rules: Vec::new(),
                        experiment_generation: Some("generation-b".into()),
                    },
                ),
            ]),
        },
    });
    loop {
        fixture.app.update();
        let stored = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
        if stored.as_ref().is_some_and(|stored| {
            stored["retained"].as_array().is_some_and(|retained| {
                retained
                    .iter()
                    .any(|record| record["flag"] == "remote.live")
            })
        }) {
            break;
        }
        assert!(
            Instant::now() < until,
            "assignment capacity prevented the independent durable disable"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert!(
        !fixture
            .app
            .world()
            .get::<crate::Current>(fixture.live)
            .unwrap()
            .0
    );
    fixture
        .app
        .world_mut()
        .write_message(crate::cache::RetireAssignments {
            store: fixture.store,
            environment: "development".into(),
            flag: "experiment.navigation".into(),
            generation: "generation-a".into(),
        });
    fixture.settle("beta", 3);
    fixture.receive(4, "generation-b", "gamma");
    fixture.settle("beta", 4);
    fixture
        .app
        .world_mut()
        .write_message(crate::cache::RetireAssignments {
            store: fixture.store,
            environment: "development".into(),
            flag: "experiment.navigation".into(),
            generation: "generation-b".into(),
        });
    fixture.settle("beta", 4);
    let stored: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(stored["assignments"].as_array().unwrap().len(), 1);
    assert_eq!(stored["assignments"][0]["generation"], "generation-b");
}
