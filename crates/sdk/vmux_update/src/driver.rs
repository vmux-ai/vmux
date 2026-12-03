use std::cell::Cell;
use std::task::Waker;
use std::thread;

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::UpdateStatus;

pub(crate) struct UpdateChannels {
    progress_rx: Receiver<UpdateStatus>,
    progress_tx: Sender<UpdateStatus>,
    done_rx: Receiver<Result<Option<String>, String>>,
    done_tx: Sender<Result<Option<String>, String>>,
}

impl UpdateChannels {
    pub(crate) fn new() -> Self {
        let (progress_tx, progress_rx) = unbounded();
        let (done_tx, done_rx) = unbounded();
        Self {
            progress_rx,
            progress_tx,
            done_rx,
            done_tx,
        }
    }

    pub(crate) fn drain_progress(&self) -> Vec<UpdateStatus> {
        let mut items = Vec::new();
        while let Ok(progress) = self.progress_rx.try_recv() {
            items.push(progress);
        }
        items
    }

    pub(crate) fn drain_done(&self) -> Vec<Result<Option<String>, String>> {
        let mut items = Vec::new();
        while let Ok(done) = self.done_rx.try_recv() {
            items.push(done);
        }
        items
    }

    pub(crate) fn clear_progress(&self) {
        while self.progress_rx.try_recv().is_ok() {}
    }

    pub(crate) fn spawn(
        &self,
        current_version: String,
        endpoint: String,
        pubkey: String,
        waker: Option<Waker>,
    ) {
        let progress_tx = self.progress_tx.clone();
        let done_tx = self.done_tx.clone();
        thread::spawn(move || {
            Self::run(
                &current_version,
                &endpoint,
                &pubkey,
                &progress_tx,
                &done_tx,
                waker.as_ref(),
            );
        });
    }

    #[cfg(test)]
    pub(crate) fn push_progress(&self, status: UpdateStatus) {
        let _ = self.progress_tx.send(status);
    }

    #[cfg(test)]
    pub(crate) fn push_done(&self, result: Result<Option<String>, String>) {
        let _ = self.done_tx.send(result);
    }

    fn wake(waker: Option<&Waker>) {
        if let Some(waker) = waker {
            waker.wake_by_ref();
        }
    }

    fn progress_step(downloaded: u64, total: u64, last_marker: u64) -> Option<u64> {
        let marker = match downloaded.saturating_mul(100).checked_div(total) {
            Some(pct) => pct.min(100),
            None => downloaded / (512 * 1024),
        };
        (marker > last_marker).then_some(marker)
    }

    fn run(
        current_version: &str,
        endpoint: &str,
        pubkey: &str,
        progress_tx: &Sender<UpdateStatus>,
        done_tx: &Sender<Result<Option<String>, String>>,
        waker: Option<&Waker>,
    ) {
        let current: semver::Version = match current_version.parse() {
            Ok(version) => version,
            Err(error) => {
                let _ = done_tx.send(Err(format!("bad current version: {error}")));
                Self::wake(waker);
                return;
            }
        };
        let url = match endpoint.parse() {
            Ok(url) => url,
            Err(error) => {
                let _ = done_tx.send(Err(format!("bad endpoint URL: {error}")));
                Self::wake(waker);
                return;
            }
        };
        let config = cargo_packager_updater::Config {
            endpoints: vec![url],
            pubkey: pubkey.to_string(),
            ..Default::default()
        };
        let update = match cargo_packager_updater::check_update(current, config) {
            Ok(Some(update)) => update,
            Ok(None) => {
                let _ = done_tx.send(Ok(None));
                Self::wake(waker);
                return;
            }
            Err(error) => {
                let _ = done_tx.send(Err(format!("{error}")));
                Self::wake(waker);
                return;
            }
        };
        let version = update.version.clone();
        let downloaded = Cell::new(0u64);
        let total = Cell::new(0u64);
        let marker = Cell::new(0u64);
        let on_chunk = |chunk_len: usize, content_len: Option<u64>| {
            if total.get() == 0
                && let Some(content_len) = content_len
            {
                total.set(content_len);
            }
            downloaded.set(downloaded.get().saturating_add(chunk_len as u64));
            if let Some(next_marker) =
                Self::progress_step(downloaded.get(), total.get(), marker.get())
            {
                marker.set(next_marker);
                let _ = progress_tx.send(UpdateStatus::downloading(
                    version.clone(),
                    downloaded.get(),
                    total.get(),
                ));
                Self::wake(waker);
            }
        };
        let on_finish = || {
            let _ = progress_tx.send(UpdateStatus::installing(version.clone()));
            Self::wake(waker);
        };
        match update.download_and_install_extended(on_chunk, on_finish) {
            Ok(()) => {
                let _ = done_tx.send(Ok(Some(version)));
                Self::wake(waker);
            }
            Err(error) => {
                let _ = done_tx.send(Err(format!("install failed: {error}")));
                Self::wake(waker);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_step_emits_on_percent_increase() {
        assert_eq!(UpdateChannels::progress_step(50, 100, 0), Some(50));
        assert_eq!(UpdateChannels::progress_step(50, 100, 50), None);
        assert_eq!(UpdateChannels::progress_step(100, 100, 50), Some(100));
    }

    #[test]
    fn progress_step_caps_at_100() {
        assert_eq!(UpdateChannels::progress_step(250, 100, 0), Some(100));
    }

    #[test]
    fn progress_step_unknown_total_buckets_by_512k() {
        let bucket = 512 * 1024;
        assert_eq!(UpdateChannels::progress_step(0, 0, 0), None);
        assert_eq!(UpdateChannels::progress_step(bucket + 1, 0, 0), Some(1));
        assert_eq!(UpdateChannels::progress_step(bucket + 1, 0, 1), None);
    }
}
