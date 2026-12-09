use std::cell::Cell;
use std::task::Waker;

use vmux_ecs::channel::ChannelSender;

use crate::{UpdateEvent, UpdateSchedule, UpdateStatus};

pub(crate) struct UpdateDriver;

impl UpdateDriver {
    pub(crate) fn spawn(
        current_version: String,
        endpoint: String,
        pubkey: String,
        sender: ChannelSender<UpdateEvent>,
        waker: Option<Waker>,
    ) {
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
            .spawn(async move {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    Self::run(
                        &current_version,
                        &endpoint,
                        &pubkey,
                        &sender,
                        waker.as_ref(),
                    );
                }));
                if outcome.is_err() {
                    let _ =
                        sender.send(UpdateEvent::Done(Err("update check panicked".to_string())));
                    Self::wake(waker.as_ref());
                }
            })
            .detach();
    }

    fn wake(waker: Option<&Waker>) {
        if let Some(waker) = waker {
            waker.wake_by_ref();
        }
    }

    fn parse_https_endpoint(endpoint: &str) -> Result<url::Url, String> {
        let url: url::Url = endpoint
            .parse()
            .map_err(|error| format!("bad endpoint URL: {error}"))?;
        if url.scheme() != "https" {
            return Err("update endpoint URL must use https".to_string());
        }
        Ok(url)
    }

    fn run(
        current_version: &str,
        endpoint: &str,
        pubkey: &str,
        sender: &ChannelSender<UpdateEvent>,
        waker: Option<&Waker>,
    ) {
        let current: semver::Version = match current_version.parse() {
            Ok(version) => version,
            Err(error) => {
                let _ = sender.send(UpdateEvent::Done(Err(format!(
                    "bad current version: {error}"
                ))));
                Self::wake(waker);
                return;
            }
        };
        let url: url::Url = match Self::parse_https_endpoint(endpoint) {
            Ok(url) => url,
            Err(error) => {
                let _ = sender.send(UpdateEvent::Done(Err(error)));
                Self::wake(waker);
                return;
            }
        };
        if pubkey.trim().is_empty() {
            let _ = sender.send(UpdateEvent::Done(Err(
                "update public key is not configured".to_string(),
            )));
            Self::wake(waker);
            return;
        }
        let config = cargo_packager_updater::Config {
            endpoints: vec![url],
            pubkey: pubkey.to_string(),
            ..Default::default()
        };
        let update = match cargo_packager_updater::check_update(current, config) {
            Ok(Some(update)) => update,
            Ok(None) => {
                let _ = sender.send(UpdateEvent::Done(Ok(None)));
                Self::wake(waker);
                return;
            }
            Err(error) => {
                let _ = sender.send(UpdateEvent::Done(Err(format!("{error}"))));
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
                UpdateSchedule::progress_step(downloaded.get(), total.get(), marker.get())
            {
                marker.set(next_marker);
                let _ = sender.send(UpdateEvent::Progress(UpdateStatus::downloading(
                    version.clone(),
                    downloaded.get(),
                    total.get(),
                )));
                Self::wake(waker);
            }
        };
        let on_finish = || {
            let _ = sender.send(UpdateEvent::Progress(UpdateStatus::installing(
                version.clone(),
            )));
            Self::wake(waker);
        };
        match update.download_and_install_extended(on_chunk, on_finish) {
            Ok(()) => {
                let _ = sender.send(UpdateEvent::Done(Ok(Some(version))));
                Self::wake(waker);
            }
            Err(error) => {
                let _ = sender.send(UpdateEvent::Done(Err(format!("install failed: {error}"))));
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
        assert_eq!(UpdateSchedule::progress_step(50, 100, 0), Some(50));
        assert_eq!(UpdateSchedule::progress_step(50, 100, 50), None);
        assert_eq!(UpdateSchedule::progress_step(100, 100, 50), Some(100));
    }

    #[test]
    fn progress_step_caps_at_100() {
        assert_eq!(UpdateSchedule::progress_step(250, 100, 0), Some(100));
    }

    #[test]
    fn progress_step_unknown_total_buckets_by_512k() {
        let bucket = 512 * 1024;
        assert_eq!(UpdateSchedule::progress_step(0, 0, 0), None);
        assert_eq!(UpdateSchedule::progress_step(bucket + 1, 0, 0), Some(1));
        assert_eq!(UpdateSchedule::progress_step(bucket + 1, 0, 1), None);
    }

    #[test]
    fn parse_https_endpoint_rejects_cleartext_http() {
        assert!(UpdateDriver::parse_https_endpoint("https://releases.vmux.ai/latest.json").is_ok());
        assert!(UpdateDriver::parse_https_endpoint("http://releases.vmux.ai/latest.json").is_err());
        assert!(UpdateDriver::parse_https_endpoint("file:///tmp/latest.json").is_err());
    }
}
