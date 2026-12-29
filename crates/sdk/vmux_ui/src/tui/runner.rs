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

pub struct TuiRunner {
    options: TerminalOptions,
}

impl Default for TuiRunner {
    fn default() -> Self {
        Self::new(TerminalOptions::default())
    }
}

impl TuiRunner {
    const ANIMATION_INTERVAL: Duration = Duration::from_millis(80);
    const IDLE_POLL_TIMEOUT: Duration = Duration::from_secs(1);

    pub fn new(options: TerminalOptions) -> Self {
        Self { options }
    }

    pub fn run(self, mut app: App) -> Result<AppExit, TerminalError> {
        let (wake_tx, wake_rx) = mpsc::sync_channel::<()>(64);
        let waker = Waker::from(Arc::new(ChannelWaker(wake_tx)));
        let driver = TerminalDriver::try_from((self.options, waker.clone()))?;

        app.finish();
        app.cleanup();
        app.world_mut().insert_resource(JobWake(waker));
        app.world_mut().insert_non_send(driver);

        loop {
            app.update();
            if let Some(exit) = app.should_exit() {
                app.world_mut().remove_non_send::<TerminalDriver>();
                return Ok(exit);
            }
            let animated = app
                .world_mut()
                .query::<&TuiAnimationActive>()
                .iter(app.world())
                .any(|active| active.0);
            let wait = if animated {
                Self::ANIMATION_INTERVAL
            } else {
                Self::IDLE_POLL_TIMEOUT
            };
            let _ = wake_rx.recv_timeout(wait);
            while wake_rx.try_recv().is_ok() {}
        }
    }
}
