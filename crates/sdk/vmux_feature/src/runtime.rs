use std::collections::BTreeMap;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::Revision;

use crate::flag::{
    Configuration, Context, ContextFailure, Decision, Declaration, Details, OfflinePolicy,
    Retention, Snapshot, Source, Value,
};
use crate::manifest::FeatureManifest;
use crate::snapshot::Document;

pub struct FeaturePlugin;

impl bevy_app::Plugin for FeaturePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Now>()
            .init_resource::<OverridePolicy>()
            .add_message::<Tick>()
            .add_message::<Receive>()
            .add_message::<SnapshotAccepted>()
            .add_message::<RefreshFailed>()
            .add_message::<Changed>()
            .add_message::<Decided>()
            .configure_sets(
                Update,
                (
                    Set::Clock,
                    Set::Prepare,
                    Set::Accept,
                    Set::Evaluate,
                    Set::Retain,
                    Set::Publish,
                )
                    .chain(),
            )
            .add_systems(Update, advance.in_set(Set::Clock))
            .add_systems(Update, (accept, fail, expire).chain().in_set(Set::Accept))
            .add_systems(Update, evaluate.in_set(Set::Evaluate))
            .add_systems(Update, (install, project).chain().in_set(Set::Publish));
    }
}

#[vmux_ecs::system_set]
pub enum Set {
    Clock,
    Prepare,
    Accept,
    Evaluate,
    Retain,
    Publish,
}

#[derive(Component)]
#[require(Revision, Generation, Lease)]
pub struct Provider;

#[derive(Component)]
pub struct ReleaseProvider;

#[derive(Component)]
pub struct InstallationScope;

#[derive(Bundle)]
pub struct ProviderBundle {
    pub provider: Provider,
    pub name: Name,
}

impl ProviderBundle {
    pub fn new(environment: &str) -> Self {
        Self {
            provider: Provider,
            name: Name::new(environment.to_string()),
        }
    }
}

#[derive(Component)]
#[component(immutable)]
#[require(Current, Revision)]
pub struct Definition {
    pub source: Entity,
    pub index: usize,
    pub scope: Entity,
}

impl Definition {
    pub fn bundle(
        provider: Entity,
        source: Entity,
        index: usize,
        scope: Entity,
        declaration: &Declaration,
    ) -> impl Bundle {
        (
            Self {
                source,
                index,
                scope,
            },
            Name::new(declaration.key.clone()),
            ChildOf(provider),
        )
    }
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Current(pub bool);

#[derive(Component)]
pub struct Failure;

#[derive(Component, Default)]
pub struct Generation(pub u64);

#[derive(Message)]
pub struct Tick(pub u64);

#[derive(Message)]
pub struct Receive {
    pub provider: Entity,
    pub generation: u64,
    pub document: Document,
    pub source: Source,
    pub receipt: Option<Entity>,
}

#[derive(Message)]
pub struct SnapshotAccepted {
    pub provider: Entity,
    pub generation: u64,
    pub receipt: Option<Entity>,
    pub document: Document,
    pub source: Source,
}

#[derive(Message)]
pub struct RefreshFailed {
    pub provider: Entity,
    pub generation: u64,
}

#[derive(Message)]
pub struct Changed {
    pub entity: Entity,
    pub enabled: bool,
    pub revision: u64,
}

#[derive(Message)]
pub struct Decided {
    pub entity: Entity,
    pub decision: Decision<Value>,
}

#[derive(Component)]
pub struct DevelopmentOverride(pub Value);

#[derive(Resource, Default)]
pub struct OverridePolicy {
    pub(crate) allowed: bool,
}

impl OverridePolicy {
    pub fn development() -> Self {
        Self { allowed: true }
    }
}

#[derive(Component, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EvaluationFailure(pub String);

#[derive(Component)]
pub(crate) struct EvaluatedDecision {
    pub(crate) value: Value,
    pub(crate) details: Details,
}

#[derive(Component)]
pub(crate) struct EvaluatedFailure(pub(crate) String);

#[derive(Component, Default)]
pub(crate) struct Lease {
    pub(crate) generation: u64,
    pub(crate) issued_at: u64,
    pub(crate) valid_until: u64,
    pub(crate) fingerprint: [u8; 32],
    pub(crate) available: bool,
    pub(crate) source: Source,
}

#[derive(Component)]
struct Published;

#[derive(Resource, Default)]
pub(crate) struct Now(pub(crate) u64);

fn advance(mut ticks: MessageReader<Tick>, mut now: ResMut<Now>) {
    for tick in ticks.read() {
        now.0 = now.0.max(tick.0);
    }
}

fn accept(
    mut input: MessageReader<Receive>,
    mut providers: Query<(&Name, &mut Revision, &Generation, &mut Lease), With<Provider>>,
    values: Query<(Entity, &Name, &ChildOf), With<Published>>,
    now: Res<Now>,
    mut receipts: MessageWriter<SnapshotAccepted>,
    mut commands: Commands,
) {
    let mut accepted = BTreeMap::new();
    for input in input.read() {
        let Ok((environment, mut revision, generation, mut lease)) =
            providers.get_mut(input.provider)
        else {
            continue;
        };
        if generation.0 != input.generation {
            continue;
        }
        if !input.document.is_valid(environment.as_str(), now.0)
            || !matches!(input.source, Source::Cloud | Source::Cache)
        {
            commands.entity(input.provider).insert(Failure);
            continue;
        }
        if input.document.revision < revision.0 {
            continue;
        }
        let fingerprint = input.document.fingerprint();
        if input.document.revision == revision.0
            && (fingerprint != lease.fingerprint
                || input.document.issued_at < lease.issued_at
                || (input.source == Source::Cache
                    && lease.available
                    && lease.source == Source::Cloud
                    && input.document.issued_at == lease.issued_at))
        {
            continue;
        }
        revision.0 = input.document.revision;
        *lease = Lease {
            generation: input.generation,
            issued_at: input.document.issued_at,
            valid_until: input.document.valid_until,
            fingerprint,
            available: true,
            source: input.source,
        };
        accepted.insert(input.provider, input);
        commands.entity(input.provider).remove::<Failure>();
    }
    for (provider, input) in accepted {
        receipts.write(SnapshotAccepted {
            provider,
            generation: input.generation,
            receipt: input.receipt,
            document: input.document.clone(),
            source: input.source,
        });
        let mut remaining = input.document.flags.clone();
        for (entity, name, owner) in &values {
            if owner.parent() != provider {
                continue;
            }
            if let Some(published) = remaining.remove(name.as_str()) {
                commands.entity(entity).insert(published);
            } else {
                commands.entity(entity).despawn();
            }
        }
        for (key, value) in remaining {
            commands.spawn((Name::new(key), ChildOf(provider), Published, value));
        }
    }
}

fn fail(
    mut failures: MessageReader<RefreshFailed>,
    mut providers: Query<(&Generation, &mut Lease), With<Provider>>,
    mut commands: Commands,
) {
    for failure in failures.read() {
        let Ok((generation, _lease)) = providers.get_mut(failure.provider) else {
            continue;
        };
        if generation.0 != failure.generation {
            continue;
        }
        commands.entity(failure.provider).insert(Failure);
    }
}

fn expire(mut providers: Query<(&Generation, &mut Lease), With<Provider>>, now: Res<Now>) {
    for (generation, mut lease) in &mut providers {
        if now.0 >= lease.valid_until || generation.0 != lease.generation {
            lease.available = false;
        }
    }
}

fn evaluate(
    providers: Query<(&Name, &Revision, &Generation, &Lease), With<Provider>>,
    published: Query<(&Name, &ChildOf, &Configuration), With<Published>>,
    definitions: Query<
        (
            Entity,
            &ChildOf,
            &Definition,
            Option<&Retention>,
            Option<&DevelopmentOverride>,
        ),
        Without<Provider>,
    >,
    bindings: Bindings,
    now: Res<Now>,
    overrides: Res<OverridePolicy>,
    mut commands: Commands,
) {
    for (entity, owner, definition, retained, development_override) in &definitions {
        let (declaration, context) = match bindings.resolve(definition) {
            Ok(bound) => bound,
            Err(failure) => {
                commands
                    .entity(entity)
                    .remove::<EvaluatedDecision>()
                    .insert(EvaluatedFailure(failure.0));
                continue;
            }
        };
        let mut snapshot = None;
        let mut configuration = None;
        if let Ok((environment, revision, generation, lease)) = providers.get(owner.parent())
            && revision.0 > 0
            && lease.generation == generation.0
        {
            snapshot = Some(Snapshot {
                environment: environment.as_str().into(),
                revision: revision.0,
                issued_at: lease.issued_at,
                valid_until: lease.valid_until,
                source: lease.source,
            });
            if lease.available {
                for (key, provider, value) in &published {
                    if provider.parent() == owner.parent() && key.as_str() == declaration.key {
                        configuration = Some(value);
                        break;
                    }
                }
            }
        }
        let retention = match declaration.offline {
            OfflinePolicy::Default => Retention::absent(),
            OfflinePolicy::RetainOff => retained.copied().unwrap_or(Retention::restoring()),
        };
        let development_override = if overrides.allowed {
            development_override.map(|value| &value.0)
        } else {
            None
        };
        match declaration.decide(
            context,
            configuration,
            snapshot.as_ref(),
            development_override,
            retention,
            now.0,
        ) {
            Ok(decision) => {
                commands
                    .entity(entity)
                    .remove::<EvaluatedFailure>()
                    .insert(EvaluatedDecision {
                        value: decision.value,
                        details: decision.details,
                    });
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<EvaluatedDecision>()
                    .insert(EvaluatedFailure(error.to_string()));
            }
        }
    }
}

#[derive(SystemParam)]
pub(crate) struct Bindings<'w, 's> {
    sources: Query<'w, 's, &'static FeatureManifest>,
    contexts: Query<'w, 's, &'static Context>,
    failures: Query<'w, 's, &'static ContextFailure>,
}

impl Bindings<'_, '_> {
    pub(crate) fn resolve(
        &self,
        definition: &Definition,
    ) -> Result<(&Declaration, &Context), EvaluationFailure> {
        let source = self
            .sources
            .get(definition.source)
            .map_err(|_| EvaluationFailure("flag declaration source is missing".into()))?;
        let declaration = source
            .flags
            .get(definition.index)
            .ok_or_else(|| EvaluationFailure("flag declaration is missing".into()))?;
        let context = self.contexts.get(definition.scope).map_err(|_| {
            EvaluationFailure(
                self.failures
                    .get(definition.scope)
                    .map_or("flag context is missing", |failure| failure.0.as_str())
                    .into(),
            )
        })?;
        Ok((declaration, context))
    }
}

fn install(
    evaluations: Query<
        (
            Entity,
            Option<&EvaluatedDecision>,
            Option<&EvaluatedFailure>,
            Option<&Decision<Value>>,
            Option<&EvaluationFailure>,
        ),
        Or<(With<EvaluatedDecision>, With<EvaluatedFailure>)>,
    >,
    mut changes: MessageWriter<Changed>,
    mut commands: Commands,
) {
    for (entity, evaluated_decision, evaluated_failure, current, failure) in &evaluations {
        let mut target = commands.entity(entity);
        target.remove::<(EvaluatedDecision, EvaluatedFailure)>();
        if let Some(evaluated) = evaluated_decision {
            let decision = Decision {
                value: evaluated.value.clone(),
                details: evaluated.details.clone(),
            };
            if current != Some(&decision) {
                target.insert(decision);
            }
            target.remove::<EvaluationFailure>();
        } else if let Some(evaluated) = evaluated_failure {
            let error = EvaluationFailure(evaluated.0.clone());
            if failure == Some(&error) {
                continue;
            }
            target.remove::<(
                Decision<Value>,
                Decision<bool>,
                Decision<String>,
                Decision<i64>,
                Decision<f64>,
                Decision<serde_json::Value>,
            )>();
            target.insert((Current(false), Revision(0), error));
            changes.write(Changed {
                entity,
                enabled: false,
                revision: 0,
            });
        }
    }
}

fn project(
    decisions: Query<(Entity, &Decision<Value>), bevy_ecs::query::Changed<Decision<Value>>>,
    mut changes: MessageWriter<Changed>,
    mut decided: MessageWriter<Decided>,
    mut commands: Commands,
) {
    for (entity, decision) in &decisions {
        let revision = decision
            .details
            .snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.revision);
        let mut target = commands.entity(entity);
        target.remove::<(
            Decision<bool>,
            Decision<String>,
            Decision<i64>,
            Decision<f64>,
            Decision<serde_json::Value>,
        )>();
        let enabled = match &decision.value {
            Value::Boolean(value) => {
                target.insert(
                    Decision::<bool>::try_from(decision.clone()).expect("typed boolean decision"),
                );
                *value
            }
            Value::String(_) => {
                target.insert(
                    Decision::<String>::try_from(decision.clone()).expect("typed string decision"),
                );
                false
            }
            Value::Integer(_) => {
                target.insert(
                    Decision::<i64>::try_from(decision.clone()).expect("typed integer decision"),
                );
                false
            }
            Value::Float(_) => {
                target.insert(
                    Decision::<f64>::try_from(decision.clone())
                        .expect("typed finite float decision"),
                );
                false
            }
            Value::Json(_) => {
                target.insert(
                    Decision::<serde_json::Value>::try_from(decision.clone())
                        .expect("typed JSON decision"),
                );
                false
            }
        };
        target.insert((Current(enabled), Revision(revision)));
        changes.write(Changed {
            entity,
            enabled,
            revision,
        });
        decided.write(Decided {
            entity,
            decision: decision.clone(),
        });
    }
}

#[cfg(test)]
mod tests;
