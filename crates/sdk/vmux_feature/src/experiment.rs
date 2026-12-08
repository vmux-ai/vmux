use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use crate::cache::{AssignmentCapacity, Binding, SaveAssignment, StoreFailure};
use crate::flag::{Assignment, Class, Configuration, Decision, Details, Lifecycle, Reason, Value};
use crate::runtime::{Bindings, Evaluated};
use crate::{Definition, EvaluationFailure, Set};

pub struct ExperimentPlugin;

impl bevy_app::Plugin for ExperimentPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Activate>()
            .add_systems(
                Update,
                (restore, select)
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

#[derive(SystemParam)]
struct Catalog<'w, 's> {
    configurations: Query<'w, 's, (&'static Name, &'static ChildOf, &'static Configuration)>,
    assignments: Query<'w, 's, (Entity, &'static ChildOf, &'static Assignment)>,
}

impl Catalog<'_, '_> {
    fn generation(&self, provider: Entity, key: &str) -> Option<&str> {
        for (name, parent, configuration) in &self.configurations {
            if parent.parent() == provider && name.as_str() == key {
                return configuration.experiment_generation.as_deref();
            }
        }
        None
    }

    fn assignment(
        &self,
        store: Entity,
        environment: &str,
        generation: &str,
        key: &str,
        subject: &crate::flag::Subject,
    ) -> Option<(Entity, &Assignment)> {
        for (entity, parent, assignment) in &self.assignments {
            if parent.parent() == store
                && crate::flag::AssignmentOps(assignment).matches(
                    environment,
                    generation,
                    key,
                    subject,
                )
            {
                return Some((entity, assignment));
            }
        }
        None
    }
}

fn restore(
    mut evaluations: Query<(Entity, &Definition, &ChildOf, &mut Evaluated)>,
    bindings: Bindings,
    providers: Query<(&Name, &Binding)>,
    catalog: Catalog,
    mut commands: Commands,
) {
    for (entity, definition, parent, mut evaluated) in &mut evaluations {
        let Ok((declaration, context)) = bindings.resolve(definition) else {
            continue;
        };
        if declaration.class != Class::Experiment || declaration.lifecycle == Lifecycle::Retired {
            continue;
        }
        let Ok((environment, binding)) = providers.get(parent.parent()) else {
            continue;
        };
        let Some(generation) = catalog.generation(parent.parent(), &declaration.key) else {
            continue;
        };
        let Some((selected, assignment)) = catalog.assignment(
            binding.store,
            environment.as_str(),
            generation,
            &declaration.key,
            &context.subject,
        ) else {
            continue;
        };
        let Ok(decision) = &mut evaluated.0 else {
            continue;
        };
        if !DecisionCandidate(decision).is_experiment_candidate() {
            continue;
        }
        if assignment.value.value_type() != declaration.value_type {
            evaluated.0 = Err(EvaluationFailure(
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

struct DecisionCandidate<'a>(&'a Decision<Value>);

impl DecisionCandidate<'_> {
    fn is_experiment_candidate(&self) -> bool {
        self.0.details.snapshot.as_ref().is_some_and(|snapshot| {
            matches!(
                snapshot.source,
                crate::flag::Source::Cloud | crate::flag::Source::Cache
            )
        }) && !matches!(
            self.0.details.reason,
            Reason::ProviderUnavailable
                | Reason::MissingContext
                | Reason::TypeError
                | Reason::DevelopmentOverride
        )
    }
}

type AssignmentFailures<'w, 's> =
    Query<'w, 's, (), Or<(With<StoreFailure>, With<AssignmentCapacity>)>>;

fn select(
    mut evaluations: Query<(
        Entity,
        &Definition,
        &ChildOf,
        &mut Evaluated,
        Option<&Selecting>,
    )>,
    bindings: Bindings,
    providers: Query<(&Name, &Binding)>,
    catalog: Catalog,
    failures: AssignmentFailures,
    mut requests: MessageWriter<SaveAssignment>,
    mut commands: Commands,
) {
    for (entity, definition, owner, mut evaluated, pending) in &mut evaluations {
        let Ok((declaration, context)) = bindings.resolve(definition) else {
            continue;
        };
        if declaration.class != Class::Experiment || declaration.lifecycle == Lifecycle::Retired {
            continue;
        }
        let Ok((environment, binding)) = providers.get(owner.parent()) else {
            continue;
        };
        let Some(generation) = catalog.generation(owner.parent(), &declaration.key) else {
            continue;
        };
        let Ok(decision) = &mut evaluated.0 else {
            continue;
        };
        if !DecisionCandidate(decision).is_experiment_candidate()
            || decision.details.reason == Reason::StickyAssignment
        {
            continue;
        }
        let matches = |assignment: &Assignment| {
            crate::flag::AssignmentOps(assignment).matches(
                environment.as_str(),
                generation,
                &declaration.key,
                &context.subject,
            )
        };
        if failures.contains(binding.store) {
            commands.entity(entity).remove::<Selecting>();
            evaluated.0 = Err(EvaluationFailure(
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
        evaluated.0 = Err(EvaluationFailure(
            "experiment assignment awaits durable acknowledgement".into(),
        ));
    }
}

#[derive(SystemParam)]
struct Exposures<'w, 's> {
    entries: Query<'w, 's, (&'static ChildOf, &'static Exposure)>,
    now: Res<'w, crate::runtime::Now>,
}

fn activate(
    mut requests: MessageReader<Activate>,
    evaluations: Query<(&Definition, &ChildOf, &Decision<Value>, &Selected)>,
    bindings: Bindings,
    providers: Query<&Binding>,
    assignments: Query<(&ChildOf, &Assignment)>,
    exposures: Exposures,
    mut commands: Commands,
) {
    let mut accepted = std::collections::BTreeSet::new();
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
        let Ok((declaration, context)) = bindings.resolve(definition) else {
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
        if exposures.entries.iter().any(|(parent, exposure)| {
            parent.parent() == request.evaluation && exposure.activation == request.activation
        }) {
            continue;
        }
        let Some(snapshot) = &decision.details.snapshot else {
            continue;
        };
        if !snapshot.is_valid(exposures.now.0) {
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
