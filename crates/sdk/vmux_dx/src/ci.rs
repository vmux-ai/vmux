#[cfg(feature = "ci")]
use bevy_app::{App, Plugin, Update};
#[cfg(feature = "ci")]
use bevy_ecs::prelude::*;

#[cfg(feature = "ci-runtime")]
pub use runtime::{CiPlugin, CiRun, Feature as CiFeature};

#[cfg(feature = "ci")]
use crate::debug;
#[cfg(feature = "ci")]
use crate::host_steps::{NativeRunner, NativeStep, ReadyNativeStep};
#[cfg(feature = "ci")]
use crate::steps::{CompilerLintStep, NativeInputsStep, ScopeStep};
#[cfg(feature = "ci")]
use crate::{Assigned, ExecutionSet, Lease, Started};
#[cfg(all(feature = "ci", feature = "ci-syntax"))]
use ci_changes::Changes;
#[cfg(feature = "ci")]
use ci_scope::ScopeRun;

#[cfg(feature = "ci")]
pub mod architecture;
#[cfg(feature = "ci")]
pub mod check;
#[cfg(all(feature = "ci", feature = "ci-syntax"))]
mod ci_changes;
#[cfg(feature = "ci")]
mod ci_scope;
#[cfg(feature = "ci")]
mod compiler_lint;
#[cfg(feature = "ci-runtime")]
mod runtime;
#[cfg(feature = "ci-runtime")]
mod storage;

#[cfg(feature = "ci")]
pub struct CiWorkflowPlugin;

#[cfg(feature = "ci")]
impl Plugin for CiWorkflowPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            CiPlugin,
            check::CheckPlugin,
            compiler_lint::CompilerLintPlugin,
        ))
        .add_systems(Update, start_compiler_lint.in_set(ExecutionSet::Dispatch))
        .add_systems(
            Update,
            (run_scope, run_native).in_set(ExecutionSet::RunNative),
        );
    }
}

#[cfg(feature = "ci")]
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

#[cfg(feature = "ci")]
fn run_scope(steps: Query<(&ScopeStep, NativeStep), ReadyNativeStep>, mut runner: NativeRunner) {
    for (step, target) in &steps {
        let args = step.0.clone();
        if runner.spawn(&target, "Select CI scope", move |checkout, _, _, _, _| {
            ScopeRun::try_from((checkout.root.clone(), args.as_slice())).map(|_| ())
        }) {
            break;
        }
    }
}

#[cfg(feature = "ci")]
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
                    Changes::try_from((checkout.root.clone(), args.as_slice())).map(|_| ())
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
