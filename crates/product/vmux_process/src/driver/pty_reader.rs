use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use vmux_ecs::TokioRuntime;

pub(crate) struct PtyReader;

impl PtyReader {
    pub(crate) fn join(handle: Option<JoinHandle<()>>) {
        let Some(handle) = handle else {
            return;
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        while !handle.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(crate) fn blocking_handle() -> tokio::runtime::Handle {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            return handle;
        }
        static FALLBACK: OnceLock<TokioRuntime> = OnceLock::new();
        vmux_ecs::TokioRuntimeOps(FALLBACK.get_or_init(TokioRuntime::new))
            .handle()
            .clone()
    }

    pub(crate) fn schedule_wake(
        delay: Duration,
        tx: mpsc::UnboundedSender<()>,
        pending: Arc<AtomicBool>,
    ) {
        Self::blocking_handle().spawn(async move {
            tokio::time::sleep(delay).await;
            pending.store(false, Ordering::Release);
            let _ = tx.send(());
        });
    }
}
