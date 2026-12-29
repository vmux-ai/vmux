use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};
use vmux_flag::cache::{Binding, RetireAssignments};
use vmux_flag::flag::{Context, Value};
use vmux_flag::inspection::{AssignmentSummary, ContextEntry, InspectionEntry};
use vmux_flag::{Definition, DevelopmentOverride, FlagDeclarations, OverridePolicy, Provider};

use super::Selection;
use crate::feature_flags::state::{
    AssignmentRow, ContextRow, FeatureAssignmentRetireRequest, FeatureOverrideClearRequest,
    FeatureOverrideInputRequest, FeatureOverrideRequest, InspectionRow,
};

pub(super) struct OverridesPlugin;

impl Plugin for OverridesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(
            FeatureOverrideRequest,
            FeatureOverrideInputRequest,
            FeatureOverrideClearRequest,
            FeatureAssignmentRetireRequest,
        )>::default())
            .add_observer(input_override)
            .add_observer(apply)
            .add_observer(clear)
            .add_observer(retire);
    }
}

#[derive(Component)]
pub(super) struct OverrideOutcome(pub(super) String);

impl From<ContextEntry> for ContextRow {
    fn from(entry: ContextEntry) -> Self {
        Self {
            attribute: entry.attribute,
            value: entry.value,
        }
    }
}

impl From<InspectionEntry> for InspectionRow {
    fn from(entry: InspectionEntry) -> Self {
        Self {
            key: entry.key,
            scope: entry.scope,
            scope_kind: entry.scope_kind,
            context_generation: entry.context_generation,
            value_type: entry.value_type,
            class: entry.class,
            owner: entry.owner,
            expiry: entry.expiry,
            lifecycle: entry.lifecycle,
            default: entry.default,
            effective: entry.effective,
            source: entry.source,
            reason: entry.reason,
            variant: entry.variant,
            snapshot_revision: entry.snapshot_revision,
            valid_until: entry.valid_until,
            snapshot_age: entry.snapshot_age,
            retained_revision: entry.retained_revision,
            local_override: entry.local_override,
            override_input: None,
            context: entry.context.into_iter().map(ContextRow::from).collect(),
        }
    }
}

impl From<AssignmentSummary> for AssignmentRow {
    fn from(summary: AssignmentSummary) -> Self {
        Self {
            key: summary.key,
            generation: summary.generation,
            subjects: summary.subjects,
            active: summary.active,
        }
    }
}

fn input_override(
    trigger: On<UiEvent<FeatureOverrideInputRequest>>,
    mut selections: Query<&mut Selection>,
) {
    let request = &trigger.event().payload;
    if let Ok(mut selection) = selections.get_mut(trigger.event().page)
        && selection.key == request.key
    {
        selection
            .override_inputs
            .insert(request.scope.clone(), request.value.clone());
    }
}

fn apply(
    trigger: On<UiEvent<FeatureOverrideRequest>>,
    sources: Query<&FlagDeclarations>,
    evaluations: Query<(Entity, &Definition, &ChildOf)>,
    contexts: Query<&Context>,
    providers: Query<&Name, With<Provider>>,
    policy: Query<&OverridePolicy>,
    mut selections: Query<&mut Selection>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let mut target = None;
    if policy
        .single()
        .is_ok_and(|policy| *policy == OverridePolicy::development())
    {
        for (entity, definition, parent) in &evaluations {
            let Ok(context) = contexts.get(definition.scope) else {
                continue;
            };
            let Ok(provider) = providers.get(parent.parent()) else {
                continue;
            };
            if context.subject.key != request.scope
                || context.generation != request.context_generation
                || provider.as_str() != request.environment
            {
                continue;
            }
            let Ok(source) = sources.get(definition.source) else {
                continue;
            };
            let Some(declaration) = source
                .0
                .get(definition.index)
                .filter(|d| d.key == request.key)
            else {
                continue;
            };
            if target.replace((entity, declaration)).is_some() {
                target = None;
                break;
            }
        }
    }
    let message = match target {
        Some((entity, declaration)) => {
            match Value::try_from((declaration.value_type, request.value.as_str())) {
                Ok(value) => {
                    commands.entity(entity).insert(DevelopmentOverride(value));
                    if let Ok(mut selection) = selections.get_mut(trigger.event().page) {
                        selection.override_inputs.remove(&request.scope);
                    }
                    String::new()
                }
                Err(_) => "features-override-invalid".into(),
            }
        }
        None => "features-override-unavailable".into(),
    };
    commands
        .entity(trigger.event().page)
        .try_insert(OverrideOutcome(message));
}

fn clear(
    trigger: On<UiEvent<FeatureOverrideClearRequest>>,
    sources: Query<&FlagDeclarations>,
    evaluations: Query<(Entity, &Definition, &ChildOf)>,
    contexts: Query<&Context>,
    providers: Query<&Name, With<Provider>>,
    policy: Query<&OverridePolicy>,
    mut selections: Query<&mut Selection>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let mut target = None;
    if policy
        .single()
        .is_ok_and(|policy| *policy == OverridePolicy::development())
    {
        for (entity, definition, parent) in &evaluations {
            let Ok(context) = contexts.get(definition.scope) else {
                continue;
            };
            let Ok(provider) = providers.get(parent.parent()) else {
                continue;
            };
            if context.subject.key != request.scope
                || context.generation != request.context_generation
                || provider.as_str() != request.environment
            {
                continue;
            }
            let Ok(source) = sources.get(definition.source) else {
                continue;
            };
            if source
                .0
                .get(definition.index)
                .is_none_or(|d| d.key != request.key)
            {
                continue;
            }
            if target.replace(entity).is_some() {
                target = None;
                break;
            }
        }
    }
    let message = match target {
        Some(entity) => {
            commands.entity(entity).remove::<DevelopmentOverride>();
            if let Ok(mut selection) = selections.get_mut(trigger.event().page) {
                selection.override_inputs.remove(&request.scope);
            }
            String::new()
        }
        None => "features-override-unavailable".into(),
    };
    commands
        .entity(trigger.event().page)
        .try_insert(OverrideOutcome(message));
}

fn retire(
    trigger: On<UiEvent<FeatureAssignmentRetireRequest>>,
    policy: Query<&OverridePolicy>,
    sources: Query<&FlagDeclarations>,
    environments: Query<(&Name, &Binding), With<Provider>>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let allowed = policy
        .single()
        .is_ok_and(|policy| *policy == OverridePolicy::development())
        && sources.iter().any(|declarations| {
            declarations
                .0
                .iter()
                .any(|declaration| declaration.key == request.key)
        });
    if !allowed {
        commands
            .entity(trigger.event().page)
            .try_insert(OverrideOutcome("features-assignment-unavailable".into()));
        return;
    }
    for (provider_env, binding) in &environments {
        if provider_env.as_str() != request.environment {
            continue;
        }
        commands.write_message(RetireAssignments {
            store: binding.store,
            environment: request.environment.clone(),
            flag: request.key.clone(),
            generation: request.generation.clone(),
        });
    }
}
