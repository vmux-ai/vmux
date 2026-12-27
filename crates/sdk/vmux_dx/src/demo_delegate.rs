use std::env;
use std::ffi::OsString;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use crate::ExecutionSet;
use crate::host_steps::{NativeRunner, NativeStep, ReadyNativeStep};
use crate::steps::{DemoCommandStep, ScreenshotCommandStep};

pub(crate) struct DemoPlugin;

impl bevy_app::Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, run_delegate.in_set(ExecutionSet::RunNative));
    }
}

fn run_delegate(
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
                crate::native::NativeWeb(crate::native::Native::new(checkout, env))
                    .run_demo_delegate(&args)
            },
        ) {
            break;
        }
    }
}
