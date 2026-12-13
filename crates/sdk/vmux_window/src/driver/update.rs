use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::task::Waker;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::read::GzDecoder;
use serde::Deserialize;
use vmux_ecs::channel::ChannelSender;
use vmux_http::client::{HttpClient, HttpClientConfig, HttpClientRequest, RedirectPolicy};

use crate::update::{UpdateEvent, UpdateSchedule, UpdateStatus};

const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_ARCHIVE_BYTES: usize = 512 * 1024 * 1024;

#[derive(Deserialize)]
struct ReleaseManifest {
    version: String,
    #[serde(default)]
    platforms: BTreeMap<String, PlatformEntry>,
}

#[derive(Deserialize)]
struct PlatformEntry {
    url: String,
    signature: String,
}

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
                    let result = Self::check_and_install(
                        &current_version,
                        &endpoint,
                        &pubkey,
                        &sender,
                        waker.as_ref(),
                    );
                    let _ = sender.send(UpdateEvent::Done(result));
                    Self::wake(waker.as_ref());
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

    fn http_client() -> Result<HttpClient, String> {
        HttpClient::new(HttpClientConfig {
            connect_timeout: Duration::from_secs(10),
            timeout: Duration::from_secs(300),
            user_agent: Some(concat!("vmux/", env!("CARGO_PKG_VERSION")).into()),
            redirect: RedirectPolicy::Custom(Arc::new(|previous, next| {
                if previous.len() >= 5 {
                    return Err("too many redirects".into());
                }
                if next.scheme() == "https" {
                    Ok(true)
                } else {
                    Err("update redirect must use https".into())
                }
            })),
            extra_root_certs_der: Vec::new(),
        })
    }

    fn platform_keys() -> &'static [&'static str] {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => &["macos-aarch64", "darwin-aarch64"],
            ("macos", "x86_64") => &["macos-x86_64", "darwin-x86_64"],
            ("linux", "x86_64") => &["linux-x86_64"],
            ("linux", "aarch64") => &["linux-aarch64"],
            ("windows", "x86_64") => &["windows-x86_64"],
            _ => &[],
        }
    }

    fn verify_signature(
        archive: &[u8],
        signature_b64: &str,
        pubkey_b64: &str,
    ) -> Result<(), String> {
        let sig_bytes = STANDARD
            .decode(signature_b64.trim())
            .map_err(|error| format!("bad update signature base64: {error}"))?;
        let sig_text = String::from_utf8(sig_bytes)
            .map_err(|error| format!("bad update signature utf8: {error}"))?;
        let signature = minisign_verify::Signature::decode(&sig_text)
            .map_err(|error| format!("bad update signature: {error}"))?;
        let key_bytes = STANDARD
            .decode(pubkey_b64.trim())
            .map_err(|error| format!("bad update pubkey base64: {error}"))?;
        let key_text = String::from_utf8(key_bytes)
            .map_err(|error| format!("bad update pubkey utf8: {error}"))?;
        let key = minisign_verify::PublicKey::decode(&key_text)
            .map_err(|error| format!("bad update pubkey: {error}"))?;
        key.verify(archive, &signature, false)
            .map_err(|error| format!("update signature verification failed: {error}"))
    }

    fn check_and_install(
        current_version: &str,
        endpoint: &str,
        pubkey: &str,
        sender: &ChannelSender<UpdateEvent>,
        waker: Option<&Waker>,
    ) -> Result<Option<String>, String> {
        let current: semver::Version = current_version
            .trim_start_matches('v')
            .parse()
            .map_err(|error| format!("bad current version: {error}"))?;
        let url = crate::update::UpdateEndpoint::try_from(endpoint)?.0;
        if pubkey.trim().is_empty() {
            return Err("update public key is not configured".to_string());
        }
        let client = Self::http_client()?;
        let manifest_resp = client
            .send(HttpClientRequest::get(url))?
            .error_for_status()?;
        let manifest_bytes = manifest_resp.read_bounded(MAX_MANIFEST_BYTES, "update manifest")?;
        let manifest: ReleaseManifest = serde_json::from_slice(&manifest_bytes)
            .map_err(|error| format!("bad update manifest: {error}"))?;
        let remote: semver::Version = manifest
            .version
            .trim_start_matches('v')
            .parse()
            .map_err(|error| format!("bad remote version: {error}"))?;
        if remote <= current {
            return Ok(None);
        }
        let platform = Self::platform_keys()
            .iter()
            .find_map(|key| manifest.platforms.get(*key))
            .ok_or_else(|| "no update asset for current platform".to_string())?;
        let asset_url = crate::update::UpdateEndpoint::try_from(platform.url.as_str())?.0;
        let version = remote.to_string();
        let archive = Self::download_archive(&client, asset_url, &version, sender, waker)?;
        Self::verify_signature(&archive, &platform.signature, pubkey)?;
        let _ = sender.send(UpdateEvent::Progress(UpdateStatus::installing(
            version.clone(),
        )));
        Self::wake(waker);
        Self::install_archive(&archive).map_err(|error| format!("install failed: {error}"))?;
        Ok(Some(version))
    }

    fn download_archive(
        client: &HttpClient,
        url: url::Url,
        version: &str,
        sender: &ChannelSender<UpdateEvent>,
        waker: Option<&Waker>,
    ) -> Result<Vec<u8>, String> {
        let mut response = client
            .send(HttpClientRequest::get(url))?
            .error_for_status()?;
        let total = response.content_length().unwrap_or(0);
        if total > MAX_ARCHIVE_BYTES as u64 {
            return Err("update archive exceeds size limit".into());
        }
        let mut bytes = Vec::new();
        let mut buf = [0u8; 32 * 1024];
        let mut marker = 0u64;
        loop {
            let count = response
                .read(&mut buf)
                .map_err(|error| format!("update download failed: {error}"))?;
            if count == 0 {
                break;
            }
            if bytes.len().saturating_add(count) > MAX_ARCHIVE_BYTES {
                return Err("update archive exceeds size limit".into());
            }
            bytes.extend_from_slice(&buf[..count]);
            if let Some(next_marker) =
                UpdateSchedule::progress_step(bytes.len() as u64, total, marker)
            {
                marker = next_marker;
                let _ = sender.send(UpdateEvent::Progress(UpdateStatus::downloading(
                    version.to_string(),
                    bytes.len() as u64,
                    total,
                )));
                Self::wake(waker);
            }
        }
        Ok(bytes)
    }

    fn install_archive(archive: &[u8]) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        let target_bundle = exe
            .ancestors()
            .find(|ancestor| ancestor.extension().is_some_and(|ext| ext == "app"))
            .map(Path::to_path_buf)
            .ok_or_else(|| "cannot locate installed app bundle for self-update".to_string())?;
        let parent = target_bundle
            .parent()
            .ok_or_else(|| "app bundle has no parent directory".to_string())?;
        let stamp = std::process::id();
        let stage_dir = parent.join(format!(".vmux-update-stage-{stamp}"));
        let backup_dir = parent.join(format!(".vmux-update-backup-{stamp}"));
        let _ = fs::remove_dir_all(&stage_dir);
        let _ = fs::remove_dir_all(&backup_dir);
        fs::create_dir_all(&stage_dir).map_err(|error| error.to_string())?;
        let extract_result = Self::extract_tar_gz(archive, &stage_dir);
        if let Err(error) = extract_result {
            let _ = fs::remove_dir_all(&stage_dir);
            return Err(error);
        }
        let staged_bundle = Self::find_staged_bundle(&stage_dir)?;
        fs::rename(&target_bundle, &backup_dir).map_err(|error| {
            let _ = fs::remove_dir_all(&stage_dir);
            error.to_string()
        })?;
        if let Err(error) = fs::rename(&staged_bundle, &target_bundle) {
            let _ = fs::rename(&backup_dir, &target_bundle);
            let _ = fs::remove_dir_all(&stage_dir);
            return Err(error.to_string());
        }
        let _ = fs::remove_dir_all(&backup_dir);
        let _ = fs::remove_dir_all(&stage_dir);
        Ok(())
    }

    fn find_staged_bundle(stage_dir: &Path) -> Result<PathBuf, String> {
        for entry in fs::read_dir(stage_dir).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path();
            if path.is_dir() && path.extension().is_some_and(|ext| ext == "app") {
                return Ok(path);
            }
        }
        Err("update archive did not contain a .app bundle".into())
    }

    fn extract_tar_gz(archive: &[u8], stage_dir: &Path) -> Result<(), String> {
        let mut tar_archive = tar::Archive::new(GzDecoder::new(archive));
        for entry in tar_archive.entries().map_err(|error| error.to_string())? {
            let mut entry = entry.map_err(|error| error.to_string())?;
            let rel = entry.path().map_err(|error| error.to_string())?;
            if rel.is_absolute()
                || rel
                    .components()
                    .any(|component| matches!(component, Component::ParentDir))
            {
                return Err("update archive contains unsafe path".into());
            }
            entry
                .unpack_in(stage_dir)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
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
        assert!(
            crate::update::UpdateEndpoint::try_from("https://releases.vmux.ai/latest.json").is_ok()
        );
        assert!(
            crate::update::UpdateEndpoint::try_from("http://releases.vmux.ai/latest.json").is_err()
        );
        assert!(crate::update::UpdateEndpoint::try_from("file:///tmp/latest.json").is_err());
    }
}
