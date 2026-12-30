use std::collections::BTreeSet;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use crate::cache::{AssignmentCapacity, Binding, SaveAssignment, StoreFailure};
use crate::flag::{
    Assignment, Class, Configuration, Decision, Details, Lifecycle, Reason, Source, ValidSnapshot,
    Value, ValueType,
};
use crate::runtime::{BindingTarget, EvaluatedDecision, EvaluatedFailure, Now};
use crate::{Definition, Set};

pub struct ExperimentPlugin;

impl bevy_app::Plugin for ExperimentPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Activate>()
            .add_systems(
                Update,
                (restore, ApplyDeferred, select)
                    .chain()
                    .after(Set::Evaluate)
                    .before(Set::Publish),
            )
            .add_systems(Update, activate.after(Set::Publish));
    }
}

#[derive(Message)]
pub struct Activate {
    pub evaluation: Entity,
    pub activation: String,
    pub context_generation: u64,
}

#[derive(Component, Clone)]
#[component(immutable)]
pub struct Exposure {
    pub activation: String,
    pub assignment: Assignment,
    pub decision: Details,
}

#[derive(Component)]
struct Selecting(Assignment);

#[derive(Component)]
struct Selected(Entity);

fn restore(
    mut evaluations: Query<(Entity, &Definition, &ChildOf, &mut EvaluatedDecision)>,
    targets: Query<BindingTarget>,
    providers: Query<(&Name, &Binding)>,
    configurations: Query<(&Name, &ChildOf, &Configuration)>,
    assignments: Query<(Entity, &ChildOf, &Assignment)>,
    mut commands: Commands,
) {
    for (entity, definition, parent, mut decision) in &mut evaluations {
        let Some(declaration) = targets
            .get(definition.source)
            .ok()
            .and_then(|target| target.declarations)
            .and_then(|source| source.0.get(definition.index))
        else {
            continue;
        };
        let Some(context) = targets
            .get(definition.scope)
            .ok()
            .and_then(|target| target.context)
        else {
            continue;
        };
        if declaration.class != Class::Experiment || declaration.lifecycle == Lifecycle::Retired {
            continue;
        }
        let Ok((environment, binding)) = providers.get(parent.parent()) else {
            continue;
        };
        let Some(generation) = configurations
            .iter()
            .find_map(|(name, owner, configuration)| {
                (owner.parent() == parent.parent() && name.as_str() == declaration.key)
                    .then_some(configuration.experiment_generation.as_deref())
                    .flatten()
            })
        else {
            continue;
        };
        let Some((selected, assignment)) =
            assignments.iter().find_map(|(row, owner, assignment)| {
                (owner.parent() == binding.store
                    && *assignment
                        == (
                            environment.as_str(),
                            generation,
                            declaration.key.as_str(),
                            &context.subject,
                        ))
                    .then_some((row, assignment))
            })
        else {
            continue;
        };
        let candidate = decision
            .details
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| matches!(snapshot.source, Source::Cloud | Source::Cache))
            && !matches!(
                decision.details.reason,
                Reason::ProviderUnavailable
                    | Reason::MissingContext
                    | Reason::TypeError
                    | Reason::DevelopmentOverride
            );
        if !candidate {
            continue;
        }
        if ValueType::from(&assignment.value) != declaration.value_type {
            commands
                .entity(entity)
                .remove::<EvaluatedDecision>()
                .insert(EvaluatedFailure(
                    "stored experiment assignment has an incompatible type".into(),
                ));
            continue;
        }
        decision.value = assignment.value.clone();
        decision.details.variant = assignment.variant.clone();
        decision.details.reason = Reason::StickyAssignment;
        commands
            .entity(entity)
            .remove::<Selecting>()
            .insert(Selected(selected));
    }
}

fn select(
    evaluations: Query<(
        Entity,
        &Definition,
        &ChildOf,
        &EvaluatedDecision,
        Option<&Selecting>,
    )>,
    targets: Query<BindingTarget>,
    providers: Query<(&Name, &Binding)>,
    configurations: Query<(&Name, &ChildOf, &Configuration)>,
    failures: Query<(), Or<(With<StoreFailure>, With<AssignmentCapacity>)>>,
    mut requests: MessageWriter<SaveAssignment>,
    mut commands: Commands,
) {
    for (entity, definition, owner, decision, pending) in &evaluations {
        let Some(declaration) = targets
            .get(definition.source)
            .ok()
            .and_then(|target| target.declarations)
            .and_then(|source| source.0.get(definition.index))
        else {
            continue;
        };
        let Some(context) = targets
            .get(definition.scope)
            .ok()
            .and_then(|target| target.context)
        else {
            continue;
        };
        if declaration.class != Class::Experiment || declaration.lifecycle == Lifecycle::Retired {
            continue;
        }
        let Ok((environment, binding)) = providers.get(owner.parent()) else {
            continue;
        };
        let Some(generation) = configurations
            .iter()
            .find_map(|(name, parent, configuration)| {
                (parent.parent() == owner.parent() && name.as_str() == declaration.key)
                    .then_some(configuration.experiment_generation.as_deref())
                    .flatten()
            })
        else {
            continue;
        };
        let candidate = decision
            .details
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| matches!(snapshot.source, Source::Cloud | Source::Cache))
            && !matches!(
                decision.details.reason,
                Reason::ProviderUnavailable
                    | Reason::MissingContext
                    | Reason::TypeError
                    | Reason::DevelopmentOverride
            );
        if !candidate || decision.details.reason == Reason::StickyAssignment {
            continue;
        }
        let matches = |assignment: &Assignment| {
            *assignment
                == (
                    environment.as_str(),
                    generation,
                    declaration.key.as_str(),
                    &context.subject,
                )
        };
        if failures.contains(binding.store) {
            commands
                .entity(entity)
                .remove::<(Selecting, EvaluatedDecision)>()
                .insert(EvaluatedFailure(
                    "experiment assignment storage is unavailable".into(),
                ));
            continue;
        }
        if pending.is_none_or(|pending| !matches(&pending.0)) {
            let assignment = Assignment {
                environment: environment.as_str().into(),
                generation: generation.into(),
                flag: declaration.key.clone(),
                subject: context.subject.clone(),
                value: decision.value.clone(),
                variant: decision.details.variant.clone(),
            };
            requests.write(SaveAssignment {
                store: binding.store,
                assignment: assignment.clone(),
            });
            commands.entity(entity).insert(Selecting(assignment));
        }
        commands
            .entity(entity)
            .remove::<EvaluatedDecision>()
            .insert(EvaluatedFailure(
                "experiment assignment awaits durable acknowledgement".into(),
            ));
    }
}

fn activate(
    mut requests: MessageReader<Activate>,
    evaluations: Query<(&Definition, &ChildOf, &Decision<Value>, &Selected)>,
    targets: Query<BindingTarget>,
    providers: Query<&Binding>,
    assignments: Query<(&ChildOf, &Assignment)>,
    exposures: Query<(&ChildOf, &Exposure)>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    let mut accepted = BTreeSet::new();
    for request in requests.read() {
        if request.activation.is_empty()
            || request.activation.len() > 128
            || request.activation.chars().any(char::is_control)
        {
            continue;
        }
        if !accepted.insert((request.evaluation, request.activation.as_str())) {
            continue;
        }
        let Ok((definition, owner, decision, selected)) = evaluations.get(request.evaluation)
        else {
            continue;
        };
        if decision.details.reason != Reason::StickyAssignment {
            continue;
        }
        let Some(declaration) = targets
            .get(definition.source)
            .ok()
            .and_then(|target| target.declarations)
            .and_then(|source| source.0.get(definition.index))
        else {
            continue;
        };
        let Some(context) = targets
            .get(definition.scope)
            .ok()
            .and_then(|target| target.context)
        else {
            continue;
        };
        if decision.details.context_generation != context.generation {
            continue;
        }
        if request.context_generation != context.generation {
            continue;
        }
        let Ok(binding) = providers.get(owner.parent()) else {
            continue;
        };
        if exposures.iter().any(|(parent, exposure)| {
            parent.parent() == request.evaluation && exposure.activation == request.activation
        }) {
            continue;
        }
        let Some(snapshot) = &decision.details.snapshot else {
            continue;
        };
        if ValidSnapshot::try_from((snapshot, now)).is_err() {
            continue;
        }
        let Ok((parent, assignment)) = assignments.get(selected.0) else {
            continue;
        };
        if parent.parent() != binding.store
            || assignment.environment != snapshot.environment
            || assignment.flag != declaration.key
            || assignment.subject != context.subject
            || assignment.value != decision.value
            || assignment.variant != decision.details.variant
        {
            continue;
        }
        commands.spawn((
            Name::new("Experiment exposure"),
            ChildOf(request.evaluation),
            Exposure {
                activation: request.activation.clone(),
                assignment: assignment.clone(),
                decision: decision.details.clone(),
            },
        ));
    }
}

#[cfg(test)]
mod tests;
