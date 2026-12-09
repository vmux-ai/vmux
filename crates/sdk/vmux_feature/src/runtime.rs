use std::collections::BTreeMap;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::Revision;

use crate::flag::{
    Configuration, Context, ContextFailure, Decision, Declaration, OfflinePolicy, Retention,
    Snapshot, Source, Value,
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

impl Provider {
    pub fn bundle(environment: &str) -> impl Bundle {
        (Self, Name::new(environment.to_string()))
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
pub(crate) struct Evaluated(
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(crate)  Result<Decision<Value>, EvaluationFailure>,
);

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

#[cfg(feature = "http")]
pub(crate) struct NowOps<'a>(pub(crate) &'a Now);

#[cfg(feature = "http")]
impl NowOps<'_> {
    pub(crate) fn fresh(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(self.0.0, |time| time.as_secs().max(self.0.0))
    }
}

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

type Definitions<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Definition,
        Option<&'static Retention>,
        Option<&'static DevelopmentOverride>,
    ),
    Without<Provider>,
>;

fn evaluate(
    providers: Query<(&Name, &Revision, &Generation, &Lease), With<Provider>>,
    published: Query<(&Name, &ChildOf, &Configuration), With<Published>>,
    definitions: Definitions,
    bindings: Bindings,
    now: Res<Now>,
    overrides: Res<OverridePolicy>,
    mut commands: Commands,
) {
    for (entity, owner, definition, retained, development_override) in &definitions {
        let (declaration, context) = match bindings.resolve(definition) {
            Ok(bound) => bound,
            Err(failure) => {
                commands.entity(entity).insert(Evaluated(Err(failure)));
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
        let decision = declaration
            .decide(
                context,
                configuration,
                snapshot.as_ref(),
                development_override,
                retention,
                now.0,
            )
            .map_err(EvaluationFailure);
        commands.entity(entity).insert(Evaluated(decision));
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

type Evaluations<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Evaluated,
        Option<&'static Decision<Value>>,
        Option<&'static EvaluationFailure>,
    ),
>;

fn install(evaluations: Evaluations, mut changes: MessageWriter<Changed>, mut commands: Commands) {
    for (entity, evaluated, current, failure) in &evaluations {
        let mut target = commands.entity(entity);
        target.remove::<Evaluated>();
        match &evaluated.0 {
            Ok(decision) => {
                if current != Some(decision) {
                    target.insert(decision.clone());
                }
                target.remove::<EvaluationFailure>();
            }
            Err(error) => {
                if failure == Some(error) {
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
                target.insert((Current(false), Revision(0), error.clone()));
                changes.write(Changed {
                    entity,
                    enabled: false,
                    revision: 0,
                });
            }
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
