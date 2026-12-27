use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use super::super::{Completed, IoEmit, IoRequest, LatestRead, ReadFilter, ReadRow};
use super::{Phase, PlanFilter, PlanRow, PlanStep};
use crate::ci::runtime::io::fs::{Print, Written};
use crate::ci::runtime::io::process::{Captured, CapturedText};

pub(super) struct OutputPlugin;

impl bevy_app::Plugin for OutputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (presentation_start, presentation_compare, emit)
                .chain()
                .in_set(PlanStep::Output),
        );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct Results<'w, 's> {
    print_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<PrintSlot>>,
    changed_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<ChangedSlot>>,
    before_mode_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<BeforeModeSlot>>,
    after_mode_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<AfterModeSlot>>,
    before_workflow_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<BeforeWorkflowSlot>>,
    after_workflow_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<AfterWorkflowSlot>>,
}

#[derive(Component)]
struct PrintSlot;

#[derive(Component)]
struct ChangedSlot;
#[derive(Component)]
struct BeforeModeSlot;
#[derive(Component)]
struct AfterModeSlot;
#[derive(Component)]
struct BeforeWorkflowSlot;
#[derive(Component)]
struct AfterWorkflowSlot;
fn presentation_start(mut plans: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, context, settings, plan, mut phase, mut sequence) in &mut plans {
        if *phase != Phase::Presentation {
            continue;
        }
        let file = ".github/workflows/ci.yml";
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            crate::ci::runtime::io::process::Capture::git(
                &context.root,
                &settings.0,
                &[
                    "diff",
                    "--name-only",
                    "--no-renames",
                    "-z",
                    &plan.base,
                    &plan.tree,
                    "--",
                ],
            ),
            ChangedSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            crate::ci::runtime::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["ls-tree", &plan.base, "--", file],
            ),
            BeforeModeSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            crate::ci::runtime::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["ls-tree", &plan.tree, "--", file],
            ),
            AfterModeSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            crate::ci::runtime::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["show", &format!("{}:{file}", plan.base)],
            ),
            BeforeWorkflowSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            crate::ci::runtime::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["show", &format!("{}:{file}", plan.tree)],
            ),
            AfterWorkflowSlot,
        )));
        *phase = Phase::Comparing;
    }
}
fn presentation_compare(mut plans: Query<PlanRow, PlanFilter>, results: Results) {
    for (entity, _, _, mut plan, mut phase, _) in &mut plans {
        if *phase != Phase::Comparing {
            continue;
        }
        let Some(changed) = LatestRead::from((&results.changed_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(before_mode) = LatestRead::from((&results.before_mode_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(after_mode) = LatestRead::from((&results.after_mode_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(before) = LatestRead::from((&results.before_workflow_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(after) = LatestRead::from((&results.after_workflow_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        plan.presentation_only = changed.is_ok_and(|value| value == ".github/workflows/ci.yml\0")
            && before_mode.is_ok_and(|value| value.starts_with("100644 blob "))
            && after_mode.is_ok_and(|value| value.starts_with("100644 blob "));
        if plan.presentation_only {
            plan.presentation_only = match (before, after) {
                (Ok(before), Ok(after)) => super::EquivalentWorkflow::from((before, after)).0,
                _ => false,
            };
        }
        *phase = Phase::Emit;
    }
}
fn emit(mut plans: Query<PlanRow, PlanFilter>, mut commands: Commands, results: Results) {
    for (entity, _, _, plan, mut phase, mut sequence) in &mut plans {
        if *phase == Phase::Emit {
            commands.spawn(IoEmit::from((
                entity,
                &mut *sequence,
                Print(plan.to_string().into_bytes()),
                PrintSlot,
            )));
            *phase = Phase::Printed;
        } else if *phase == Phase::Printed
            && LatestRead::from((&results.print_slot_written, entity))
                .0
                .is_some()
        {
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}
