use std::collections::BTreeMap;
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use bevy_ecs::prelude::Resource;

use crate::Result;
use crate::demo::run::publish::{
    DemoCdnManifest, R2Credentials, Sha256Hex, SigV4Signer, SignedPut,
};
use crate::demo::run::sync::RecordedDemo;

use super::media::DemosRonSync;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct DemoEnvConfig {
    pub home_dir: Option<PathBuf>,
    pub gemini_model: Option<String>,
    pub rustup_home: Option<String>,
    pub cargo_home: Option<String>,
    pub github_step_summary: Option<PathBuf>,
    pub r2_account_id: Option<String>,
    pub cloudflare_account_id: Option<String>,
    pub r2_access_key_id: Option<String>,
    pub r2_secret_access_key: Option<String>,
    pub r2_bucket: Option<String>,
    pub media_base_url: Option<String>,
}

pub(crate) struct ProcessDemoEnv;

impl From<ProcessDemoEnv> for DemoEnvConfig {
    fn from(_: ProcessDemoEnv) -> Self {
        let mut config = Self {
            home_dir: vmux_path::UserHome::current().map(PathBuf::from),
            ..Self::default()
        };
        for (key, value) in env::vars() {
            match key.as_str() {
                "GEMINI_MODEL" => config.gemini_model = Some(value),
                "RUSTUP_HOME" => config.rustup_home = Some(value),
                "CARGO_HOME" => config.cargo_home = Some(value),
                "GITHUB_STEP_SUMMARY" if !value.trim().is_empty() => {
                    config.github_step_summary = Some(PathBuf::from(value));
                }
                "VMUX_MEDIA_R2_ACCOUNT_ID" => config.r2_account_id = Some(value),
                "CLOUDFLARE_ACCOUNT_ID" => config.cloudflare_account_id = Some(value),
                "VMUX_MEDIA_R2_ACCESS_KEY_ID" => config.r2_access_key_id = Some(value),
                "VMUX_MEDIA_R2_SECRET_ACCESS_KEY" => config.r2_secret_access_key = Some(value),
                "VMUX_MEDIA_R2_BUCKET" => config.r2_bucket = Some(value),
                "VMUX_MEDIA_BASE_URL" => config.media_base_url = Some(value),
                _ => {}
            }
        }
        config
    }
}

pub(crate) struct R2EnvDefaults<'a> {
    pub(crate) bucket: &'a str,
    pub(crate) media_base_url: &'a str,
}

impl R2EnvDefaults<'_> {
    pub(crate) fn load_credentials(&self, env_config: &DemoEnvConfig) -> Result<R2Credentials> {
        let account_id = env_config
            .r2_account_id
            .as_deref()
            .or(env_config.cloudflare_account_id.as_deref())
            .ok_or("missing VMUX_MEDIA_R2_ACCOUNT_ID (or CLOUDFLARE_ACCOUNT_ID)")?;
        let access_key_id = env_config
            .r2_access_key_id
            .as_deref()
            .ok_or("missing VMUX_MEDIA_R2_ACCESS_KEY_ID")?;
        let secret_access_key = env_config
            .r2_secret_access_key
            .as_deref()
            .ok_or("missing VMUX_MEDIA_R2_SECRET_ACCESS_KEY")?;
        let bucket = env_config
            .r2_bucket
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(self.bucket);
        let media_base_url = env_config
            .media_base_url
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(self.media_base_url);
        if bucket.trim().is_empty() || media_base_url.trim().is_empty() {
            return Err("R2 bucket and media_base_url must be configured".into());
        }
        Ok(R2Credentials {
            account_id: account_id.trim().to_owned(),
            bucket: bucket.trim().to_owned(),
            access_key_id: access_key_id.trim().to_owned(),
            secret_access_key: secret_access_key.trim().to_owned(),
            media_base_url: media_base_url.trim().trim_end_matches('/').to_owned(),
        })
    }
}

pub(crate) struct PublishStore(PathBuf);

impl PublishStore {
    pub(crate) fn new(demos_ron_path: impl Into<PathBuf>) -> Self {
        Self(demos_ron_path.into())
    }

    pub(crate) fn publish_manifest(
        &self,
        manifest_path: &Path,
        creds: &R2Credentials,
        fingerprints: &BTreeMap<String, String>,
    ) -> Result<()> {
        let mut entries: Vec<RecordedDemo> =
            vmux_path::BoundedFile::read_decoded_str(manifest_path, 4 * 1024 * 1024, |raw| {
                serde_json::from_str(raw)
            })?;
        if entries.is_empty() {
            return Err("manifest contains zero recorded demos".into());
        }
        for entry in &mut entries {
            if entry.ui_fingerprint.is_none() {
                entry.ui_fingerprint = fingerprints.get(&entry.slug).cloned();
            }
        }
        let base_dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));
        let client = R2ObjectClient(creds.media_base_url.clone());
        for entry in &entries {
            let local_mp4 = base_dir.join(format!("{}.mp4", entry.slug));
            let mp4 = if local_mp4.is_file() {
                local_mp4
            } else {
                PathBuf::from(&entry.mp4_path)
            };
            let local_jpg = base_dir.join(format!("{}.jpg", entry.slug));
            let jpg = if local_jpg.is_file() {
                local_jpg
            } else {
                PathBuf::from(&entry.poster_path)
            };
            let mp4_bytes = vmux_path::BoundedFile::read_regular(&mp4, 256 * 1024 * 1024)?;
            let mp4_sha = String::from(Sha256Hex(&mp4_bytes));
            if !entry.mp4_sha256.is_empty() && mp4_sha != entry.mp4_sha256 {
                return Err(format!(
                    "[{}] sha256 mismatch: manifest={} file={}",
                    entry.slug, entry.mp4_sha256, mp4_sha
                )
                .into());
            }
            R2ObjectClient::upload(creds, &mp4, &entry.r2_key, "video/mp4", &mp4_sha)?;
            let jpg_bytes = vmux_path::BoundedFile::read_regular(&jpg, 32 * 1024 * 1024)?;
            let jpg_sha = String::from(Sha256Hex(&jpg_bytes));
            R2ObjectClient::upload(creds, &jpg, &entry.poster_r2_key, "image/jpeg", &jpg_sha)?;
            client.verify(&entry.r2_key, "video/mp4")?;
            client.verify(&entry.poster_r2_key, "image/jpeg")?;
            println!(
                "  [publish] {} -> {} & {} verified live",
                entry.slug, entry.r2_key, entry.poster_r2_key
            );
        }
        <()>::try_from(DemosRonSync {
            path: &self.0,
            manifest: &entries,
        })?;
        println!(
            "Published {} demo(s) to R2 and synced {}",
            entries.len(),
            self.0.display()
        );
        Ok(())
    }

    pub(crate) fn verify_cdn(&self) -> Result<()> {
        let raw = vmux_path::BoundedFile::read_regular_to_string(&self.0, 4 * 1024 * 1024)?;
        let manifest: DemoCdnManifest = raw.parse()?;
        let client = R2ObjectClient(manifest.media_base_url.clone());
        let mut failures = Vec::new();
        for (key, content_type) in &manifest.assets {
            if let Err(err) = client.verify(key, content_type) {
                failures.push(format!("{key}: {err}"));
            }
        }
        if !failures.is_empty() {
            return Err(format!(
                "CDN verification failed for {} asset(s):\n{}",
                failures.len(),
                failures.join("\n")
            )
            .into());
        }
        println!(
            "Verified {} R2 demo media asset(s) live at {}",
            manifest.assets.len(),
            manifest.media_base_url
        );
        Ok(())
    }
}

struct R2ObjectClient(String);

impl R2ObjectClient {
    fn upload(
        creds: &R2Credentials,
        file: &Path,
        key: &str,
        content_type: &str,
        sha256: &str,
    ) -> Result<()> {
        let date_out = Command::new("date")
            .args(["-u", "+%Y%m%dT%H%M%SZ"])
            .output()?;
        if !date_out.status.success() {
            return Err("failed to read UTC timestamp via date -u".into());
        }
        let amz_date = String::from_utf8_lossy(&date_out.stdout).trim().to_owned();
        let signed = SignedPut::from(SigV4Signer {
            creds,
            key,
            content_type,
            payload_sha256: sha256,
            amz_date: &amz_date,
        });
        let mut cmd = Command::new("curl");
        cmd.args(["-fsS", "-X", "PUT", &signed.url]);
        for (name, value) in &signed.headers {
            cmd.arg("-H").arg(format!("{name}: {value}"));
        }
        cmd.arg("--data-binary").arg(format!("@{}", file.display()));
        let status = cmd.status()?;
        if !status.success() {
            return Err(format!("R2 upload failed for {key}").into());
        }
        Ok(())
    }

    fn verify(&self, key: &str, expected_type: &str) -> Result<()> {
        let url = format!(
            "{}/{}",
            self.0.trim_end_matches('/'),
            key.trim_start_matches('/')
        );
        let mut cmd = Command::new("curl");
        cmd.args([
            "-sS",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code} %{content_type}",
        ]);
        if expected_type == "video/mp4" {
            cmd.args(["-r", "0-1023"]);
        } else {
            cmd.arg("-I");
        }
        cmd.arg(&url);
        let output = cmd.output()?;
        if !output.status.success() {
            return Err(format!("curl failed for {url}").into());
        }
        let summary = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let ok_code = summary.starts_with("200 ") || summary.starts_with("206 ");
        if !ok_code || !summary.contains(expected_type) {
            return Err(format!("unexpected response '{summary}' for {url}").into());
        }
        Ok(())
    }
}
