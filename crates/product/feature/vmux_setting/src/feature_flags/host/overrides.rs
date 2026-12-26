use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};
use vmux_flag::inspection::{
    AssignmentSummary, ContextEntry, FlagInspection, InspectionEntry, OverrideError,
    OverrideTargets,
};

use crate::feature_flags::state::{
    AssignmentRow, ContextRow, FeatureAssignmentRetireRequest, FeatureOverrideClearRequest,
    FeatureOverrideRequest, InspectionRow,
};

pub(super) struct OverridesPlugin;

impl Plugin for OverridesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(
            FeatureOverrideRequest,
            FeatureOverrideClearRequest,
            FeatureAssignmentRetireRequest,
        )>::default())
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

fn apply(
    trigger: On<UiEvent<FeatureOverrideRequest>>,
    targets: OverrideTargets,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let message = match targets.apply(
        &request.key,
        &request.environment,
        &request.scope,
        request.context_generation,
        &request.value,
        &mut commands,
    ) {
        Ok(()) => String::new(),
        Err(OverrideError::InvalidValue) => "features-override-invalid".into(),
        Err(OverrideError::Unavailable | OverrideError::AssignmentUnavailable) => {
            "features-override-unavailable".into()
        }
    };
    commands
        .entity(trigger.event().page)
        .try_insert(OverrideOutcome(message));
}

fn clear(
    trigger: On<UiEvent<FeatureOverrideClearRequest>>,
    targets: OverrideTargets,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let message = match targets.clear(
        &request.key,
        &request.environment,
        &request.scope,
        request.context_generation,
        &mut commands,
    ) {
        Ok(()) => String::new(),
        Err(_) => "features-override-unavailable".into(),
    };
    commands
        .entity(trigger.event().page)
        .try_insert(OverrideOutcome(message));
}

fn retire(
    trigger: On<UiEvent<FeatureAssignmentRetireRequest>>,
    inspection: FlagInspection,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    if inspection
        .retire_assignments(
            &request.key,
            &request.environment,
            &request.generation,
            &mut commands,
        )
        .is_err()
    {
        commands
            .entity(trigger.event().page)
            .try_insert(OverrideOutcome("features-assignment-unavailable".into()));
    }
}
