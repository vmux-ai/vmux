use crate::debug;
use crate::host_steps::{NativeRunner, NativeStep, ReadyNativeStep};
use crate::steps::{CompilerLintStep, NativeInputsStep, ScopeStep};
use crate::{Assigned, ExecutionSet, Lease, Started};
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

#[cfg(feature = "ci-syntax")]
use crate::ci::ci_changes::Changes;
use crate::ci::ci_scope::Scope;
use crate::ci::compiler_lint;

pub(crate) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, start_compiler_lint.in_set(ExecutionSet::Dispatch))
            .add_systems(
                Update,
                (run_scope, run_native).in_set(ExecutionSet::RunNative),
            );
    }
}

fn start_compiler_lint(
    requests: Query<(Entity, &CompilerLintStep, &Started), ReadyNativeStep>,
    leases: Query<&Lease>,
    mut commands: Commands,
) {
    for (entity, step, started) in &requests {
        commands.trigger(debug::Requested {
            entity,
            request: compiler_lint::Run {
                fixtures: step.fixtures,
                arguments: step.arguments.clone(),
            },
        });
        commands.entity(entity).insert((
            Assigned,
            debug::Lease(
                leases
                    .get(started.context)
                    .ok()
                    .map(|lease| lease.0.clone()),
            ),
        ));
    }
}

fn run_scope(steps: Query<(&ScopeStep, NativeStep), ReadyNativeStep>, mut runner: NativeRunner) {
    for (step, target) in &steps {
        let args = step.0.clone();
        if runner.spawn(&target, "Select CI scope", move |checkout, _, _, _, _| {
            Scope::new(checkout.root.clone())?.run(&args)
        }) {
            break;
        }
    }
}

fn run_native(
    steps: Query<(&NativeInputsStep, NativeStep), ReadyNativeStep>,
    mut runner: NativeRunner,
) {
    for (step, target) in &steps {
        let args = step.0.clone();
        if runner.spawn(
            &target,
            "Classify native CI inputs",
            move |checkout, _, _, _, _| {
                #[cfg(feature = "ci-syntax")]
                {
                    Changes::new(checkout.root.clone())?.run(&args)
                }
                #[cfg(not(feature = "ci-syntax"))]
                {
                    let _ = (checkout, &args);
                    Err("ci-native requires the ci-syntax CLI feature".into())
                }
            },
        ) {
            break;
        }
    }
}
