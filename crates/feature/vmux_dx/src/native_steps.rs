use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use crate::driver;
use crate::steps::{HelperStep, NativeToolsStep, PackageToolsStep, SeedStep};
use crate::{
    ExecutionSet, NativeReady, NativeRunner, Stage, dispatch_cli_compile, dispatch_cli_package,
    dispatch_desktop_package, dispatch_internal_package, dispatch_reset_layout,
    dispatch_storage_check, dispatch_storage_clean, dispatch_storage_finish,
    dispatch_storage_preflight, dispatch_storage_status, run_binaryen, run_ci_native, run_ci_scope,
    run_css, run_dioxus, run_doctor, run_flatten_web, run_internal, run_release_ios,
    run_resources_ios, run_sdk_consumer, run_simulator, run_tailwind, run_verify_ios,
};

pub(crate) struct NativeStepsPlugin;

impl bevy_app::Plugin for NativeStepsPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                ExecutionSet::Dispatch,
                ExecutionSet::RunNative,
                ExecutionSet::Finish,
            )
                .chain()
                .in_set(Stage::Execute),
        )
        .add_systems(
            Update,
            (
                (
                    dispatch_storage_check,
                    dispatch_storage_preflight,
                    dispatch_storage_finish,
                    dispatch_storage_status,
                    dispatch_storage_clean,
                    dispatch_desktop_package,
                    dispatch_cli_compile,
                    dispatch_cli_package,
                    dispatch_reset_layout,
                    dispatch_internal_package,
                )
                    .chain()
                    .in_set(ExecutionSet::Dispatch),
                (
                    (
                        run_seed,
                        run_native_tools,
                        run_helper,
                        run_package_tools,
                        run_dioxus,
                        run_binaryen,
                        run_tailwind,
                        run_resources_ios,
                        run_release_ios,
                    ),
                    (
                        run_verify_ios,
                        run_css,
                        run_flatten_web,
                        run_simulator,
                        run_doctor,
                        run_ci_scope,
                        run_ci_native,
                        run_sdk_consumer,
                        run_internal,
                    ),
                )
                    .in_set(ExecutionSet::RunNative),
            ),
        );
    }
}

fn run_seed(steps: NativeReady<SeedStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Seed target cache",
            |checkout, env, _, _, _| driver::native::Native::new(checkout, env).seed(),
        ) {
            break;
        }
    }
}

fn run_native_tools(steps: NativeReady<NativeToolsStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Prepare native tools",
            |checkout, env, _, _, _| driver::native::Native::new(checkout, env).ensure_native(),
        ) {
            break;
        }
    }
}

fn run_helper(steps: NativeReady<HelperStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Prepare CEF helper",
            |checkout, env, _, _, _| driver::native::Native::new(checkout, env).helper(),
        ) {
            break;
        }
    }
}

fn run_package_tools(steps: NativeReady<PackageToolsStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Prepare packaging tools",
            |checkout, env, _, _, _| driver::native::Native::new(checkout, env).package_tools(),
        ) {
            break;
        }
    }
}
