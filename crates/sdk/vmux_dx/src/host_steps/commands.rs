use super::NativeReady;
use super::NativeRunner;
use crate::ExecutionSet;
use crate::native::dependencies::Doctor;
use crate::native::integration::IntegrationDispatcher;
use crate::native::ios::resources::IosVerifier;
use crate::native::{Native, NativeWeb};
use crate::steps::BundleStep;
use crate::steps::ConsumerStep;
use crate::steps::CssStep;
use crate::steps::DoctorStep;
use crate::steps::ExampleStep;
use crate::steps::FlattenWebStep;
use crate::steps::InternalStep;
use crate::steps::NativeInputsStep;
use crate::steps::ScopeStep;
use crate::steps::ServeStep;
use crate::steps::SimulatorStep;
use crate::steps::VerifyIosStep;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;

pub(super) struct CommandsPlugin;

impl bevy_app::Plugin for CommandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                run_verify_ios,
                run_css,
                run_flatten_web,
                run_simulator,
                run_doctor,
                run_ci_scope,
                run_ci_native,
                run_example,
                run_serve,
                run_bundle,
                run_sdk_consumer,
                run_internal,
            )
                .in_set(ExecutionSet::RunNative),
        );
    }
}

fn run_verify_ios(steps: NativeReady<VerifyIosStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let signed = step.0;
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Verify iOS bundle",
            move |checkout, env, _, _, _| IosVerifier(Native::new(checkout, env)).verify(signed),
        ) {
            break;
        }
    }
}

fn run_css(steps: NativeReady<CssStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Build stylesheet",
            |checkout, env, _, _, _| NativeWeb(Native::new(checkout, env)).css(),
        ) {
            break;
        }
    }
}

fn run_flatten_web(steps: NativeReady<FlattenWebStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Publish web artifact",
            |checkout, env, _, _, _| NativeWeb(Native::new(checkout, env)).flatten_web(),
        ) {
            break;
        }
    }
}

fn run_simulator(steps: NativeReady<SimulatorStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Prepare simulator",
            |checkout, env, _, _, _| super::simulator::Simulator::new(checkout, env).prepare(),
        ) {
            break;
        }
    }
}

fn run_doctor(steps: NativeReady<DoctorStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Inspect tools",
            |checkout, env, _, _, _| Doctor(Native::new(checkout, env)).run(),
        ) {
            break;
        }
    }
}

fn run_ci_scope(steps: NativeReady<ScopeStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let args = step.0.clone();
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Select CI scope",
            move |checkout, _, _, _, _| {
                crate::ci_scope::Scope::new(checkout.root.clone())?.run(&args)
            },
        ) {
            break;
        }
    }
}

fn run_ci_native(steps: NativeReady<NativeInputsStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let args = step.0.clone();
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Classify native CI inputs",
            move |checkout, _, _, _, _| {
                #[cfg(feature = "ci-syntax")]
                {
                    crate::ci_changes::Changes::new(checkout.root.clone())?.run(&args)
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

fn run_example(steps: NativeReady<ExampleStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let step = step.clone();
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Run example",
            move |checkout, env, _, _, _| {
                let catalog = crate::example::Catalog::load(&checkout.root)?;
                if step.list || step.name.is_none() {
                    print!("{catalog}");
                    return Ok(());
                }
                let query = step.name.as_deref().unwrap_or_default();
                let entry = catalog.resolve(query)?;
                let plan =
                    crate::example::LaunchPlan::from_entry(entry, step.headless, &step.forward);
                plan.execute(checkout, env)
            },
        ) {
            break;
        }
    }
}

fn run_serve(steps: NativeReady<ServeStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let step = step.clone();
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Serve app",
            move |checkout, env, _, _, _| {
                let platform = step
                    .platform
                    .as_deref()
                    .map(crate::serve::ServePlatform::parse)
                    .transpose()?;
                let plan = crate::serve::ServePlan::resolve(
                    &checkout.root,
                    platform,
                    step.release,
                    &step.forward,
                )?;
                plan.execute(checkout, env)
            },
        ) {
            break;
        }
    }
}

fn run_bundle(steps: NativeReady<BundleStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let step = step.clone();
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Bundle app",
            move |checkout, env, _, _, _| {
                let platform = step
                    .platform
                    .as_deref()
                    .map(crate::bundle::BundlePlatform::parse)
                    .transpose()?;
                let plan =
                    crate::bundle::BundlePlan::resolve(&checkout.root, platform, !step.debug)?;
                plan.execute(checkout, env)
            },
        ) {
            break;
        }
    }
}

fn run_sdk_consumer(steps: NativeReady<ConsumerStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let args = step.0.clone();
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Validate public SDK",
            move |checkout, env, _, _, _| {
                crate::consumer::Consumer::new(
                    checkout.root.clone(),
                    Some(checkout.target.clone()),
                    env,
                )?
                .run(&args)
            },
        ) {
            break;
        }
    }
}

fn run_internal(steps: NativeReady<InternalStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let task = step.task.clone();
        let args = step.arguments.clone();
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Run external integration",
            move |checkout, env, _, _, _| {
                IntegrationDispatcher(Native::new(checkout, env)).run(&task, &args)
            },
        ) {
            break;
        }
    }
}
