use std::future::{Future, pending};
use std::sync::Arc;
use std::task::{Wake, Waker};
use std::time::{Duration, Instant};

use bevy_app::{App, AppExit, PluginsState, SubApp};
use bevy_ecs::message::{MessageCursor, Messages};
use bevy_ecs::prelude::{Entity, With};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use vmux_ecs::channel::ChannelWake;
use vmux_ecs::time::TimeWake;
use vmux_ecs::{
    JobWake, Shutdown, ShutdownBarrier, ShutdownComplete, ShutdownPending, ShutdownPlugin,
    ShutdownState, ShutdownTimeout, TaskWake,
};
use vmux_task::TokioTask;
pub use vmux_task::{TokioRuntime, TokioRuntimePlugin};

pub use plugin::HeadlessRunnerPlugin;
#[cfg(all(feature = "winit", not(target_os = "ios")))]
pub use winit::{WinitWake, WinitWakePlugin};

mod plugin;
#[cfg(test)]
mod tests;
#[cfg(all(feature = "winit", not(target_os = "ios")))]
pub mod winit;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParkOutcome {
    Woken,
    TimedOut,
    Shutdown,
}

#[derive(Clone)]
pub struct RunnerHandle {
    wake_tx: mpsc::UnboundedSender<()>,
    shutdown_tx: mpsc::Sender<()>,
}

impl RunnerHandle {
    pub fn wake(&self) {
        let _ = self.wake_tx.send(());
    }

    pub fn waker(&self) -> Waker {
        Waker::from(Arc::new(ChannelWaker(self.wake_tx.clone())))
    }

    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.try_send(());
    }

    pub async fn shutdown_async(&self) {
        let _ = self.shutdown_tx.send(()).await;
    }

    pub fn wake_sender(&self) -> mpsc::UnboundedSender<()> {
        self.wake_tx.clone()
    }

    pub fn shutdown_sender(&self) -> mpsc::Sender<()> {
        self.shutdown_tx.clone()
    }
}

struct ChannelWaker(mpsc::UnboundedSender<()>);

impl Wake for ChannelWaker {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.send(());
    }
}

struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub struct HeadlessTokioRunner {
    runtime: Handle,
    internal_wake_tx: mpsc::UnboundedSender<()>,
    internal_wake_rx: mpsc::UnboundedReceiver<()>,
    external_wake_rx: Option<mpsc::UnboundedReceiver<()>>,
    internal_shutdown_tx: mpsc::Sender<()>,
    internal_shutdown_rx: mpsc::Receiver<()>,
    external_shutdown_rx: Option<mpsc::Receiver<()>>,
    housekeeping_floor: Duration,
    shutdown_timeout: Option<Duration>,
    os_signals: bool,
}

impl HeadlessTokioRunner {
    pub const DEFAULT_HOUSEKEEPING_FLOOR: Duration = Duration::from_secs(1);
    const DRAIN_POLL_INTERVAL: Duration = Duration::from_millis(5);

    pub fn new(runtime: Handle) -> Self {
        let (internal_wake_tx, internal_wake_rx) = mpsc::unbounded_channel();
        let (internal_shutdown_tx, internal_shutdown_rx) = mpsc::channel(1);
        Self {
            runtime,
            internal_wake_tx,
            internal_wake_rx,
            external_wake_rx: None,
            internal_shutdown_tx,
            internal_shutdown_rx,
            external_shutdown_rx: None,
            housekeeping_floor: Self::DEFAULT_HOUSEKEEPING_FLOOR,
            shutdown_timeout: None,
            os_signals: false,
        }
    }

    pub fn handles(runtime: Handle) -> (RunnerHandle, Self) {
        let runner = Self::new(runtime);
        let handle = runner.handle();
        (handle, runner)
    }

    pub fn handle(&self) -> RunnerHandle {
        RunnerHandle {
            wake_tx: self.internal_wake_tx.clone(),
            shutdown_tx: self.internal_shutdown_tx.clone(),
        }
    }

    pub fn with_wake_channel(mut self, wake_rx: mpsc::UnboundedReceiver<()>) -> Self {
        self.external_wake_rx = Some(wake_rx);
        self
    }

    pub fn with_shutdown_channel(mut self, shutdown_rx: mpsc::Receiver<()>) -> Self {
        self.external_shutdown_rx = Some(shutdown_rx);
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

    pub fn into_runner(mut self) -> impl FnOnce(App) -> AppExit {
        move |mut app: App| self.run(&mut app)
    }

    pub fn into_future(mut self, mut app: App) -> impl Future<Output = AppExit> + Send {
        self.prepare_app(&mut app);
        Self::finalize_plugins(&mut app);
        let mut sub_app = std::mem::take(app.main_mut());
        async move {
            let _signals = self.install_os_signals();
            loop {
                sub_app.update();
                if let Some(exit) = Self::sub_app_should_exit(&sub_app) {
                    return self.finish_sub_app_async(&mut sub_app, exit).await;
                }
                if self.park_async(self.housekeeping_floor).await == ParkOutcome::Shutdown {
                    return self
                        .finish_sub_app_async(&mut sub_app, AppExit::Success)
                        .await;
                }
            }
        }
    }

    pub fn run(&mut self, app: &mut App) -> AppExit {
        self.prepare_app(app);
        let _signals = self.install_os_signals();
        Self::finalize_plugins(app);
        loop {
            app.update();
            if let Some(exit) = app.should_exit() {
                return self.finish(app, exit);
            }
            if self.park(self.housekeeping_floor) == ParkOutcome::Shutdown {
                return self.finish(app, AppExit::Success);
            }
        }
    }

    pub async fn run_async(&mut self, app: &mut App) -> AppExit {
        self.prepare_app(app);
        let _signals = self.install_os_signals();
        Self::finalize_plugins_async(app).await;
        loop {
            app.update();
            if let Some(exit) = app.should_exit() {
                return self.finish_async(app, exit).await;
            }
            if self.park_async(self.housekeeping_floor).await == ParkOutcome::Shutdown {
                return self.finish_async(app, AppExit::Success).await;
            }
        }
    }

    pub fn park(&mut self, floor: Duration) -> ParkOutcome {
        let runtime = self.runtime.clone();
        runtime.block_on(self.park_async(floor))
    }

    pub async fn park_async(&mut self, floor: Duration) -> ParkOutcome {
        let outcome = tokio::select! {
            biased;
            _ = self.internal_shutdown_rx.recv() => ParkOutcome::Shutdown,
            _ = Self::recv_shutdown(&mut self.external_shutdown_rx) => ParkOutcome::Shutdown,
            wake = Self::recv_wake(&mut self.external_wake_rx) => match wake {
                Some(()) => ParkOutcome::Woken,
                None => ParkOutcome::Shutdown,
            },
            wake = self.internal_wake_rx.recv() => match wake {
                Some(()) => ParkOutcome::Woken,
                None => ParkOutcome::Shutdown,
            },
            _ = tokio::time::sleep(floor) => ParkOutcome::TimedOut,
        };
        if outcome == ParkOutcome::Woken {
            self.drain_wakes();
        }
        outcome
    }

    pub fn try_recv_wake(&mut self) -> bool {
        let mut received = false;
        if self.internal_wake_rx.try_recv().is_ok() {
            received = true;
        }
        if let Some(external) = &mut self.external_wake_rx
            && external.try_recv().is_ok()
        {
            received = true;
        }
        received
    }

    fn prepare_app(&self, app: &mut App) {
        if !app.world().contains_resource::<ShutdownState>()
            && matches!(
                app.plugins_state(),
                PluginsState::Adding | PluginsState::Ready
            )
        {
            app.add_plugins(ShutdownPlugin);
        }
        if let Some(timeout) = self.shutdown_timeout {
            app.insert_resource(ShutdownTimeout::new(timeout));
        }
        let waker = self.handle().waker();
        if !app.world().contains_resource::<JobWake>() {
            app.insert_resource(JobWake(waker.clone()));
        }
        if !app.world().contains_resource::<ChannelWake>() {
            app.insert_resource(ChannelWake(waker.clone()));
        }
        if !app.world().contains_resource::<TaskWake>() {
            app.insert_resource(TaskWake(waker.clone()));
        }
        if !app.world().contains_resource::<TimeWake>() {
            app.insert_resource(TimeWake(waker));
        }
    }

    fn install_os_signals(&self) -> Option<AbortOnDrop> {
        if !self.os_signals {
            return None;
        }
        let shutdown_tx = self.internal_shutdown_tx.clone();
        let task = self.runtime.spawn(async move {
            Self::wait_os_signal().await;
            let _ = shutdown_tx.send(()).await;
        });
        Some(AbortOnDrop(task))
    }

    #[cfg(unix)]
    async fn wait_os_signal() {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sigterm) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = sigterm.recv() => {}
                }
            }
            Err(error) => {
                tracing::warn!(%error, "failed to install SIGTERM handler, waiting for Ctrl-C");
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }

    #[cfg(not(unix))]
    async fn wait_os_signal() {
        let _ = tokio::signal::ctrl_c().await;
    }

    fn finalize_plugins(app: &mut App) {
        while app.plugins_state() == PluginsState::Adding {
            bevy_tasks::tick_global_task_pools_on_main_thread();
        }
        if app.plugins_state() == PluginsState::Ready {
            app.finish();
        }
        if app.plugins_state() == PluginsState::Finished {
            app.cleanup();
        }
    }

    async fn finalize_plugins_async(app: &mut App) {
        while app.plugins_state() == PluginsState::Adding {
            bevy_tasks::tick_global_task_pools_on_main_thread();
            tokio::task::yield_now().await;
        }
        if app.plugins_state() == PluginsState::Ready {
            app.finish();
        }
        if app.plugins_state() == PluginsState::Finished {
            app.cleanup();
        }
    }

    fn sub_app_should_exit(sub_app: &SubApp) -> Option<AppExit> {
        let mut reader = MessageCursor::default();
        let messages = sub_app.world().get_resource::<Messages<AppExit>>()?;
        let mut messages = reader.read(messages);
        if messages.len() != 0 {
            return Some(
                messages
                    .find(|exit| exit.is_error())
                    .cloned()
                    .unwrap_or(AppExit::Success),
            );
        }
        None
    }

    fn begin_shutdown(&self, sub_app: &mut SubApp, exit: AppExit) -> (AppExit, Duration) {
        let world = sub_app.world_mut();
        let exit = if let Some(mut state) = world.get_resource_mut::<ShutdownState>() {
            vmux_ecs::ShutdownStateMut(&mut state).begin(exit.clone());
            vmux_ecs::ShutdownStateOps(&state).exit().unwrap_or(exit)
        } else {
            exit
        };
        if let Some(mut exits) = world.get_resource_mut::<Messages<AppExit>>() {
            exits.write(exit.clone());
        }
        let _ = world.try_run_schedule(bevy_app::Last);
        if let Err(error) = world.try_run_schedule(Shutdown) {
            tracing::debug!(%error, "no shutdown schedule participants");
        }
        let timeout = world
            .get_resource::<ShutdownTimeout>()
            .map(|timeout| timeout.0);
        let timeout = self
            .shutdown_timeout
            .or(timeout)
            .unwrap_or(ShutdownTimeout::DEFAULT);
        (exit, timeout)
    }

    fn finish(&mut self, app: &mut App, exit: AppExit) -> AppExit {
        let (exit, timeout) = self.begin_shutdown(app.main_mut(), exit);
        let deadline = DrainDeadline(Instant::now().checked_add(timeout));
        while DrainDeadline::has_pending_shutdown(app.main_mut()) && !deadline.expired() {
            app.update();
            if !DrainDeadline::has_pending_shutdown(app.main_mut()) {
                break;
            }
            let Some(wait) = deadline.next_wait(Self::DRAIN_POLL_INTERVAL) else {
                break;
            };
            self.park_drain(wait);
        }
        DrainDeadline::complete_shutdown(app.main_mut());
        exit
    }

    async fn finish_async(&mut self, app: &mut App, exit: AppExit) -> AppExit {
        let (exit, timeout) = self.begin_shutdown(app.main_mut(), exit);
        let deadline = DrainDeadline(Instant::now().checked_add(timeout));
        while DrainDeadline::has_pending_shutdown(app.main_mut()) && !deadline.expired() {
            app.update();
            if !DrainDeadline::has_pending_shutdown(app.main_mut()) {
                break;
            }
            let Some(wait) = deadline.next_wait(Self::DRAIN_POLL_INTERVAL) else {
                break;
            };
            self.park_drain_async(wait).await;
        }
        DrainDeadline::complete_shutdown(app.main_mut());
        exit
    }

    async fn finish_sub_app_async(&mut self, sub_app: &mut SubApp, exit: AppExit) -> AppExit {
        let (exit, timeout) = self.begin_shutdown(sub_app, exit);
        let deadline = DrainDeadline(Instant::now().checked_add(timeout));
        while DrainDeadline::has_pending_shutdown(sub_app) && !deadline.expired() {
            sub_app.update();
            if !DrainDeadline::has_pending_shutdown(sub_app) {
                break;
            }
            let Some(wait) = deadline.next_wait(Self::DRAIN_POLL_INTERVAL) else {
                break;
            };
            self.park_drain_async(wait).await;
        }
        DrainDeadline::complete_shutdown(sub_app);
        exit
    }

    fn park_drain(&mut self, wait: Duration) {
        let runtime = self.runtime.clone();
        runtime.block_on(self.park_drain_async(wait));
    }

    async fn park_drain_async(&mut self, wait: Duration) {
        tokio::select! {
            _ = self.internal_wake_rx.recv() => {}
            Some(()) = Self::recv_wake(&mut self.external_wake_rx) => {}
            _ = tokio::time::sleep(wait) => {}
        }
        self.drain_wakes();
    }

    fn drain_wakes(&mut self) {
        while self.internal_wake_rx.try_recv().is_ok() {}
        if let Some(external) = &mut self.external_wake_rx {
            while external.try_recv().is_ok() {}
        }
    }

    async fn recv_wake(rx: &mut Option<mpsc::UnboundedReceiver<()>>) -> Option<()> {
        match rx {
            Some(rx) => rx.recv().await,
            None => pending().await,
        }
    }

    async fn recv_shutdown(rx: &mut Option<mpsc::Receiver<()>>) -> Option<()> {
        match rx {
            Some(rx) => rx.recv().await,
            None => pending().await,
        }
    }
}

#[derive(Clone, Copy)]
struct DrainDeadline(Option<Instant>);

impl DrainDeadline {
    fn expired(self) -> bool {
        if self.0.is_some_and(|limit| Instant::now() >= limit) {
            tracing::warn!("shutdown drain timed out before all barriers and tasks completed");
            return true;
        }
        false
    }

    fn next_wait(self, poll_interval: Duration) -> Option<Duration> {
        let Some(limit) = self.0 else {
            return Some(poll_interval);
        };
        let remaining = limit.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            tracing::warn!("shutdown drain timed out before all barriers and tasks completed");
            return None;
        }
        Some(remaining.min(poll_interval))
    }

    fn complete_shutdown(sub_app: &mut SubApp) {
        let world = sub_app.world_mut();
        if let Some(mut state) = world.get_resource_mut::<ShutdownState>() {
            vmux_ecs::ShutdownStateMut(&mut state).finish();
        }
        if let Err(error) = world.try_run_schedule(ShutdownComplete) {
            tracing::debug!(%error, "no final shutdown schedule participants");
        }
    }

    fn has_pending_shutdown(sub_app: &mut SubApp) -> bool {
        let world = sub_app.world_mut();
        world
            .query_filtered::<Entity, With<ShutdownBarrier>>()
            .iter(world)
            .next()
            .is_some()
            || world
                .query_filtered::<&TokioTask, With<ShutdownPending>>()
                .iter(world)
                .any(|task| !vmux_task::TokioTaskOps(task).is_finished())
    }
}
