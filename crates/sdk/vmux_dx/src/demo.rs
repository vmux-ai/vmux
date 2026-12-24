use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use crate::ExecutionSet;
#[cfg(not(feature = "demo"))]
use crate::Step;
use crate::host_steps::{NativeReady, NativeRunner};
#[cfg(feature = "demo")]
use crate::{Completion, Mailbox, NativeSubmitted, Step, execution::Failure};

pub(crate) struct DemoPlugin;

impl bevy_app::Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "demo")]
        {
            app.add_plugins(vmux_demo::DemoPlugin).add_systems(
                Update,
                (start_demo, complete_demo, run_screenshot).in_set(ExecutionSet::RunNative),
            );
        }
        #[cfg(not(feature = "demo"))]
        {
            app.add_systems(Update, run_delegate.in_set(ExecutionSet::RunNative));
        }
    }
}

#[cfg(feature = "demo")]
#[derive(Component, Clone, Debug)]
pub(crate) struct DemoRecordStep(pub vmux_demo::DemoOptions);

#[cfg(feature = "demo")]
#[derive(Component, Clone, Debug)]
#[require(Step)]
pub(crate) struct StudioScreenshotStep(pub vmux_demo::StudioScreenshotPlan);

#[cfg(not(feature = "demo"))]
#[derive(Component, Clone, Debug)]
#[require(Step)]
pub(crate) struct DemoDelegateStep;

#[cfg(feature = "demo")]
fn start_demo(steps: NativeReady<DemoRecordStep>, mut commands: Commands) {
    let Some((entity, step, _, attempt, captured, checkout, _)) = steps.iter().next() else {
        return;
    };
    commands.entity(entity).insert((
        NativeSubmitted,
        vmux_demo::DemoRunRequest {
            root_op: captured.root,
            attempt: attempt.0,
            root: checkout.root.clone(),
            options: step.0.clone(),
        },
    ));
}

#[cfg(feature = "demo")]
fn complete_demo(
    mut completed: MessageReader<vmux_demo::DemoRunCompleted>,
    submitted: Query<(), With<DemoRecordStep>>,
    mailbox: Res<Mailbox>,
) {
    for event in completed.read() {
        if !submitted.contains(event.entity) {
            continue;
        }
        let result = event.result.clone().map_err(Failure::message);
        let _ = mailbox.sender.send(Completion {
            entity: event.entity,
            context: event.context,
            attempt: event.attempt,
            result,
        });
        mailbox.wake.unpark();
    }
}

#[cfg(feature = "demo")]
fn run_screenshot(steps: NativeReady<StudioScreenshotStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let plan = step.0.clone();
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Capture studio screenshot",
            move |checkout, _, _, _, _| plan.run(&checkout.root),
        ) {
            break;
        }
    }
}

#[cfg(not(feature = "demo"))]
fn run_delegate(steps: NativeReady<DemoDelegateStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Run demo tooling via vmux_demo",
            move |checkout, env, _, _, _| {
                crate::native::NativeWeb(crate::native::Native::new(checkout, env))
                    .run_demo_delegate(&args)
            },
        ) {
            break;
        }
    }
}
