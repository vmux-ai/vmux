use std::sync::{Arc, mpsc};
use std::task::{Wake, Waker};
use std::time::Duration;

use bevy_app::{App, AppExit};
use vmux_ecs::JobWake;

use crate::tui::terminal::{TerminalDriver, TerminalError, TerminalOptions};
use crate::tui::terminal_plugin::TuiAnimationActive;

struct ChannelWaker(mpsc::SyncSender<()>);

impl Wake for ChannelWaker {
    fn wake(self: Arc<Self>) {
        let _ = self.0.try_send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

#[derive(Default)]
pub struct TuiRunner {
    pub options: TerminalOptions,
}

impl TuiRunner {
    const ANIMATION_INTERVAL: Duration = Duration::from_millis(80);
    const IDLE_POLL_TIMEOUT: Duration = Duration::from_secs(1);
}

pub struct TuiRunOutcome(pub AppExit);

impl TryFrom<(TuiRunner, App)> for TuiRunOutcome {
    type Error = TerminalError;

    fn try_from((runner, mut app): (TuiRunner, App)) -> Result<Self, Self::Error> {
        let (wake_tx, wake_rx) = mpsc::sync_channel::<()>(64);
        let waker = Waker::from(Arc::new(ChannelWaker(wake_tx)));
        let driver = TerminalDriver::try_from((runner.options, waker.clone()))?;

        app.finish();
        app.cleanup();
        app.world_mut().insert_resource(JobWake(waker));
        app.world_mut().insert_non_send(driver);

        loop {
            app.update();
            if let Some(exit) = app.should_exit() {
                app.world_mut().remove_non_send::<TerminalDriver>();
                return Ok(Self(exit));
            }
            let animated = app
                .world_mut()
                .query::<&TuiAnimationActive>()
                .iter(app.world())
                .any(|active| active.0);
            let wait = if animated {
                TuiRunner::ANIMATION_INTERVAL
            } else {
                TuiRunner::IDLE_POLL_TIMEOUT
            };
            let _ = wake_rx.recv_timeout(wait);
            while wake_rx.try_recv().is_ok() {}
        }
    }
}
