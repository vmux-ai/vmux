use std::env;
use std::ffi::{OsStr, OsString};
use std::panic::{self, AssertUnwindSafe};
use std::result;
use std::sync::mpsc;
use std::thread;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use bevy_ecs::system::SystemParam;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliOutcome;

use crate::consumer::Consumer;
use crate::debug;
use crate::environment::Environment;
use crate::example::{Catalog, ExampleEntry, LaunchPlan};
use crate::execution::Failure;
use crate::native::dependencies::Doctor;
use crate::native::integration::IntegrationDispatcher;
use crate::native::ios::resources::IosVerifier;
use crate::native::serve::NativeServe;
use crate::native::tailwind::NativeTailwind;
use crate::native::{Native, NativeCargo, NativeWeb};
use crate::platform::SignalChecked;
use crate::repository::Checkout;
use crate::serve::{ServePlan, ServePlatform};
use crate::steps::{
    ConfiguredToolPath, ConsumerStep, CssStep, DemoCommandStep, DoctorStep, ExampleStep,
    FlattenWebStep, InternalStep, ProducedArtifacts, ScreenshotCommandStep, ServeStep,
    SimulatorStep, VerifyIosStep,
};
use crate::tailwind::TailwindPlan;
use crate::{
    Assigned, Attempt, Completion, ExecutionSet, InputRow, Lease, Mailbox, NativeSubmitted, Result,
    Running, Settings,
};
use simulator::Simulator;

mod setup;
mod simulator;

pub(crate) struct HostStepsPlugin;

impl bevy_app::Plugin for HostStepsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(setup::SetupPlugin).add_systems(
            Update,
            (
                run_verify_ios,
                run_css,
                run_flatten_web,
                run_simulator,
                run_doctor,
                run_example,
                run_serve,
                run_sdk_consumer,
                run_internal,
                run_demo_delegate,
            )
                .in_set(ExecutionSet::RunNative),
        );
    }
}

#[derive(QueryData)]
pub struct NativeStep {
    pub entity: Entity,
    pub parent: Option<&'static ChildOf>,
    pub attempt: &'static Attempt,
    pub captured: &'static debug::Captured,
    pub checkout: &'static Checkout,
    pub settings: &'static Settings,
}

#[derive(QueryFilter)]
pub struct ReadyNativeStep {
    _running: With<Running>,
    _unsubmitted: Without<NativeSubmitted>,
    _unassigned: Without<Assigned>,
}

#[derive(SystemParam)]
pub struct NativeRunner<'w, 's> {
    operations: Query<'w, 's, InputRow, Without<CliOutcome>>,
    mailbox: Single<'w, 's, &'static Mailbox>,
    commands: Commands<'w, 's>,
}

impl NativeRunner<'_, '_> {
    pub fn spawn<F>(
        &mut self,
        step: &NativeStepItem<'_, '_>,
        name: &'static str,
        execute: F,
    ) -> bool
    where
        F: FnOnce(
                &Checkout,
                Environment,
                &mpsc::SyncSender<(Entity, ConfiguredToolPath)>,
                &mpsc::SyncSender<(Entity, ProducedArtifacts)>,
                Entity,
            ) -> Result<()>
            + Send
            + 'static,
    {
        let entity = step.entity;
        let parent = step.parent;
        let attempt = step.attempt;
        let captured = step.captured;
        let checkout = step.checkout;
        let settings = step.settings;
        if parent.is_none_or(|parent| parent.parent() != captured.root)
            || attempt.0 != captured.attempt
        {
            self.commands.entity(entity).despawn();
            if self
                .operations
                .get(captured.root)
                .is_ok_and(|row| *row.state == OperationState::Running)
            {
                self.commands
                    .entity(captured.root)
                    .remove::<Lease>()
                    .insert((
                        OperationState::Failed,
                        CliOutcome(Err("Development step ownership changed".into())),
                    ));
            }
            return false;
        }
        let Ok(row) = self.operations.get(captured.root) else {
            return false;
        };
        let checkout = checkout.clone();
        let mut environment = settings.0.clone();
        if let Some(executable) = row.executable {
            environment.values.insert(
                ("VMUX_DX_PROVIDER_EXECUTABLE").into(),
                (executable.path.as_path().as_os_str()).into(),
            );
        }
        let lease = row.lease.map(|lease| lease.0.clone());
        let sender = self.mailbox.sender.clone();
        let tool_path_tx = self.mailbox.tool_path_tx.clone();
        let artifacts_tx = self.mailbox.artifacts_tx.clone();
        let wake = self.mailbox.wake.clone();
        let root = captured.root;
        let attempt = attempt.0;
        self.commands.entity(entity).insert(NativeSubmitted);
        thread::spawn(move || {
            let _lease = lease;
            let result = match panic::catch_unwind(AssertUnwindSafe(|| {
                SignalChecked::try_from(()).map(|value| value.0)?;
                execute(&checkout, environment, &tool_path_tx, &artifacts_tx, entity)
            })) {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(Failure::from((Failure::from(error), name))),
                Err(_) => Err(Failure::from("Development step panicked")),
            };
            let _ = sender.send(Completion {
                entity,
                context: root,
                attempt,
                result,
            });
            wake.unpark();
        });
        true
    }

    pub fn mark_submitted(&mut self, entity: Entity) {
        self.commands.entity(entity).insert(NativeSubmitted);
    }

    pub fn complete(
        &self,
        entity: Entity,
        context: Entity,
        attempt: u64,
        result: result::Result<(), String>,
    ) {
        let _ = self.mailbox.sender.send(Completion {
            entity,
            context,
            attempt,
            result: result.map_err(Failure::from),
        });
        self.mailbox.wake.unpark();
    }
}

fn run_verify_ios(
    steps: Query<(&VerifyIosStep, NativeStep), ReadyNativeStep>,
    mut runner: NativeRunner,
) {
    for (step, target) in &steps {
        let signed = step.0;
        if runner.spawn(
            &target,
            "Verify iOS bundle",
            move |checkout, env, _, _, _| {
                <()>::try_from(IosVerifier(Native::from((checkout, env)), signed))
            },
        ) {
            break;
        }
    }
}

fn run_css(steps: Query<NativeStep, (With<CssStep>, ReadyNativeStep)>, mut runner: NativeRunner) {
    for target in &steps {
        if runner.spawn(&target, "Build stylesheet", |checkout, env, _, _, _| {
            <()>::try_from(NativeWeb::Css(Native::from((checkout, env))))
        }) {
            break;
        }
    }
}

fn run_flatten_web(
    steps: Query<NativeStep, (With<FlattenWebStep>, ReadyNativeStep)>,
    mut runner: NativeRunner,
) {
    for target in &steps {
        if runner.spawn(&target, "Publish web artifact", |checkout, env, _, _, _| {
            <()>::try_from(NativeWeb::Flatten(Native::from((checkout, env))))
        }) {
            break;
        }
    }
}

fn run_simulator(
    steps: Query<NativeStep, (With<SimulatorStep>, ReadyNativeStep)>,
    mut runner: NativeRunner,
) {
    for target in &steps {
        if runner.spawn(&target, "Prepare simulator", |checkout, env, _, _, _| {
            <()>::try_from(Simulator::from((checkout, env)))
        }) {
            break;
        }
    }
}

fn run_doctor(
    steps: Query<NativeStep, (With<DoctorStep>, ReadyNativeStep)>,
    mut runner: NativeRunner,
) {
    for target in &steps {
        if runner.spawn(&target, "Inspect tools", |checkout, env, _, _, _| {
            <()>::try_from(Doctor(Native::from((checkout, env))))
        }) {
            break;
        }
    }
}

fn run_example(
    steps: Query<(&ExampleStep, NativeStep), ReadyNativeStep>,
    mut runner: NativeRunner,
) {
    for (step, target) in &steps {
        let step = step.clone();
        if runner.spawn(&target, "Run example", move |checkout, mut env, _, _, _| {
            let catalog = Catalog::try_from(checkout.root.as_path())?;
            if step.list || step.name.is_none() {
                print!("{catalog}");
                return Ok(());
            }
            let query = step.name.as_deref().unwrap_or_default();
            let entry = <&ExampleEntry>::try_from((&catalog, query))?;
            let plan = LaunchPlan::from((entry, step.headless, step.forward.as_slice()));
            if plan.headless {
                env.values
                    .insert(("VMUX_EXAMPLE_HEADLESS").into(), ("1").into());
            }
            let native = Native::from((checkout, env));
            if let Ok(tailwind) =
                TailwindPlan::try_from((checkout.root.join("examples").as_path(), false))
            {
                NativeTailwind::try_from((&native, &tailwind))?;
            }
            <()>::try_from(NativeCargo::Tool(native, OsStr::new("cargo"), &plan.args))
        }) {
            break;
        }
    }
}

fn run_serve(steps: Query<(&ServeStep, NativeStep), ReadyNativeStep>, mut runner: NativeRunner) {
    for (step, target) in &steps {
        let step = step.clone();
        if runner.spawn(&target, "Serve app", move |checkout, env, _, _, _| {
            let platform = step
                .platform
                .as_deref()
                .map(ServePlatform::try_from)
                .transpose()?;
            let plan = ServePlan::try_from((
                checkout.root.as_path(),
                platform,
                step.release,
                step.forward.as_slice(),
                &env,
            ))?;
            <()>::try_from(NativeServe(Native::from((checkout, env)), &plan))
        }) {
            break;
        }
    }
}

fn run_sdk_consumer(
    steps: Query<(&ConsumerStep, NativeStep), ReadyNativeStep>,
    mut runner: NativeRunner,
) {
    for (step, target) in &steps {
        let args = step.0.clone();
        if runner.spawn(
            &target,
            "Validate public SDK",
            move |checkout, env, _, _, _| {
                let consumer = Consumer::try_from((
                    checkout.root.clone(),
                    Some(checkout.target.clone()),
                    env,
                    args,
                ))?;
                <()>::try_from(&consumer)
            },
        ) {
            break;
        }
    }
}

fn run_internal(
    steps: Query<(&InternalStep, NativeStep), ReadyNativeStep>,
    mut runner: NativeRunner,
) {
    for (step, target) in &steps {
        let task = step.task.clone();
        let args = step.arguments.clone();
        if runner.spawn(
            &target,
            "Run external integration",
            move |checkout, env, _, _, _| {
                <()>::try_from(IntegrationDispatcher(
                    Native::from((checkout, env)),
                    &task,
                    &args,
                ))
            },
        ) {
            break;
        }
    }
}

fn run_demo_delegate(
    steps: Query<
        NativeStep,
        (
            Or<(With<DemoCommandStep>, With<ScreenshotCommandStep>)>,
            ReadyNativeStep,
        ),
    >,
    mut runner: NativeRunner,
) {
    for target in &steps {
        let args: Vec<OsString> = env::args_os().skip(1).collect();
        if runner.spawn(
            &target,
            "Run demo tooling via vmux_dx::demo",
            move |checkout, env, _, _, _| {
                <()>::try_from(NativeWeb::DemoDelegate(
                    Native::from((checkout, env)),
                    &args,
                ))
            },
        ) {
            break;
        }
    }
}
