use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use crate::ExecutionSet;
#[cfg(not(feature = "demo"))]
use crate::Step;
use crate::host_steps::{NativeRunner, NativeStep, ReadyNativeStep};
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
fn start_demo(
    steps: Query<(&DemoRecordStep, NativeStep), ReadyNativeStep>,
    mut commands: Commands,
) {
    let Some((step, target)) = steps.iter().next() else {
        return;
    };
    commands.entity(target.entity).insert((
        NativeSubmitted,
        vmux_demo::DemoRunSpec {
            root_op: target.captured.root,
            attempt: target.attempt.0,
            root: target.checkout.root.clone(),
            options: step.0.clone(),
        },
    ));
}

#[cfg(feature = "demo")]
fn complete_demo(
    mut completed: MessageReader<vmux_demo::DemoRunCompleted>,
    submitted: Query<(), With<DemoRecordStep>>,
    mailbox: Single<&Mailbox>,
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
fn run_screenshot(
    steps: Query<(&StudioScreenshotStep, NativeStep), ReadyNativeStep>,
    mut runner: NativeRunner,
) {
    for (step, target) in &steps {
        let plan = step.0.clone();
        if runner.spawn(
            &target,
            "Capture studio screenshot",
            move |checkout, _, _, _, _| plan.run(&checkout.root),
        ) {
            break;
        }
    }
}

#[cfg(not(feature = "demo"))]
fn run_delegate(
    steps: Query<NativeStep, (With<DemoDelegateStep>, ReadyNativeStep)>,
    mut runner: NativeRunner,
) {
    for target in &steps {
        let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
        if runner.spawn(
            &target,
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
