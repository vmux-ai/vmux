use std::time::Duration;

use crate::platform::runner::RunnerPlatformPlugin;
use crate::task::{TokioRuntime, TokioRuntimePlugin};
use bevy_app::{App, Plugin};
use tokio::runtime::Handle;

use super::{AppRunner, HeadlessTokioRunner};

pub struct HeadlessRunnerPlugin {
    runtime: Option<Handle>,
    housekeeping_floor: Duration,
    shutdown_timeout: Option<Duration>,
    os_signals: bool,
}

impl Default for HeadlessRunnerPlugin {
    fn default() -> Self {
        Self {
            runtime: None,
            housekeeping_floor: HeadlessTokioRunner::DEFAULT_HOUSEKEEPING_FLOOR,
            shutdown_timeout: None,
            os_signals: true,
        }
    }
}

impl HeadlessRunnerPlugin {
    pub fn headless() -> Self {
        Self {
            os_signals: false,
            ..Self::default()
        }
    }

    pub fn with_runtime(mut self, runtime: Handle) -> Self {
        self.runtime = Some(runtime);
        self
    }

    pub fn with_housekeeping_floor(mut self, floor: Duration) -> Self {
        self.housekeeping_floor = floor;
        self
    }

    pub fn with_shutdown_timeout(mut self, timeout: Duration) -> Self {
        self.shutdown_timeout = Some(timeout);
        self
    }

    pub fn with_os_signals(mut self) -> Self {
        self.os_signals = true;
        self
    }

    pub fn without_os_signals(mut self) -> Self {
        self.os_signals = false;
        self
    }
}

impl Plugin for HeadlessRunnerPlugin {
    fn build(&self, app: &mut App) {
        if let Some(handle) = &self.runtime {
            app.add_plugins(TokioRuntimePlugin::with_handle(handle.clone()));
        } else {
            app.add_plugins(TokioRuntimePlugin::default());
        }
        let handle = app.world().resource::<TokioRuntime>().handle.clone();
        let mut runner =
            HeadlessTokioRunner::new(handle).with_housekeeping_floor(self.housekeeping_floor);
        if let Some(timeout) = self.shutdown_timeout {
            runner = runner.with_shutdown_timeout(timeout);
        }
        if self.os_signals {
            app.add_plugins(RunnerPlatformPlugin);
            runner = runner.with_os_signals();
        }
        app.set_runner(AppRunner::from(runner));
    }
}
