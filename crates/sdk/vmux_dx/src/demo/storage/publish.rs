use std::collections::BTreeMap;
use std::env;
use std::error::Error;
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
            home_dir: vmux_path::UserHome::try_from(()).ok().map(PathBuf::from),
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

impl TryFrom<(&R2EnvDefaults<'_>, &DemoEnvConfig)> for R2Credentials {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((defaults, env_config): (&R2EnvDefaults<'_>, &DemoEnvConfig)) -> Result<Self> {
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
            .unwrap_or(defaults.bucket);
        let media_base_url = env_config
            .media_base_url
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(defaults.media_base_url);
        if bucket.trim().is_empty() || media_base_url.trim().is_empty() {
            return Err("R2 bucket and media_base_url must be configured".into());
        }
        Ok(Self {
            account_id: account_id.trim().to_owned(),
            bucket: bucket.trim().to_owned(),
            access_key_id: access_key_id.trim().to_owned(),
            secret_access_key: secret_access_key.trim().to_owned(),
            media_base_url: media_base_url.trim().trim_end_matches('/').to_owned(),
        })
    }
}

pub(crate) struct PublishStore<'a> {
    pub(crate) demos_ron_path: &'a Path,
    pub(crate) manifest_path: &'a Path,
    pub(crate) creds: &'a R2Credentials,
    pub(crate) fingerprints: &'a BTreeMap<String, String>,
}

impl TryFrom<PublishStore<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        PublishStore {
            demos_ron_path,
            manifest_path,
            creds,
            fingerprints,
        }: PublishStore<'_>,
    ) -> Result<Self> {
        let mut entries: Vec<RecordedDemo> = String::try_from(vmux_path::BoundedRegular(
            manifest_path.as_ref(),
            4 * 1024 * 1024,
        ))
        .map_err(vmux_path::FileCodecError::Io)
        .and_then(|text| {
            let raw: &str = &text;
            ({ serde_json::from_str(raw) }).map_err(vmux_path::FileCodecError::Decode)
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
        for entry in &entries {
            let resolve = |ext: &str, fallback: &str| {
                let local = base_dir.join(format!("{}.{ext}", entry.slug));
                if local.is_file() {
                    local
                } else {
                    PathBuf::from(fallback)
                }
            };
            let (mp4, jpg) = (
                resolve("mp4", &entry.mp4_path),
                resolve("jpg", &entry.poster_path),
            );
            let assets = [
                (
                    &mp4,
                    entry.r2_key.as_str(),
                    "video/mp4",
                    256 * 1024 * 1024,
                    entry.mp4_sha256.as_str(),
                ),
                (
                    &jpg,
                    entry.poster_r2_key.as_str(),
                    "image/jpeg",
                    32 * 1024 * 1024,
                    "",
                ),
            ];
            for (file, key, content_type, limit, expected_sha) in assets {
                let bytes = Vec::<u8>::try_from(vmux_path::BoundedRegular(file.as_ref(), limit))?;
                let sha256 = String::from(Sha256Hex(&bytes));
                if !expected_sha.is_empty() && sha256 != expected_sha {
                    return Err(format!(
                        "[{}] sha256 mismatch: manifest={expected_sha} file={sha256}",
                        entry.slug
                    )
                    .into());
                }
                Self::try_from(R2ObjectClient::Upload {
                    creds,
                    file,
                    key,
                    content_type,
                    sha256: &sha256,
                })?;
                Self::try_from(R2ObjectClient::Verify {
                    base_url: &creds.media_base_url,
                    key,
                    expected_type: content_type,
                })?;
            }
            println!(
                "  [publish] {} -> {} & {} verified live",
                entry.slug, entry.r2_key, entry.poster_r2_key
            );
        }
        Self::try_from(DemosRonSync {
            path: demos_ron_path,
            manifest: &entries,
        })?;
        println!(
            "Published {} demo(s) to R2 and synced {}",
            entries.len(),
            demos_ron_path.display()
        );
        Ok(())
    }
}

impl TryFrom<&Path> for DemoCdnManifest {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(demos_ron_path: &Path) -> Result<Self> {
        let raw = String::try_from(vmux_path::BoundedRegular(
            demos_ron_path.as_ref(),
            4 * 1024 * 1024,
        ))?;
        let manifest: Self = raw.parse()?;
        let mut failures = Vec::new();
        for (key, content_type) in &manifest.assets {
            if let Err(err) = <()>::try_from(R2ObjectClient::Verify {
                base_url: &manifest.media_base_url,
                key,
                expected_type: content_type,
            }) {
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
        Ok(manifest)
    }
}

enum R2ObjectClient<'a> {
    Upload {
        creds: &'a R2Credentials,
        file: &'a Path,
        key: &'a str,
        content_type: &'a str,
        sha256: &'a str,
    },
    Verify {
        base_url: &'a str,
        key: &'a str,
        expected_type: &'a str,
    },
}

impl TryFrom<R2ObjectClient<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(req: R2ObjectClient<'_>) -> Result<Self> {
        match req {
            R2ObjectClient::Upload {
                creds,
                file,
                key,
                content_type,
                sha256,
            } => {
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
            R2ObjectClient::Verify {
                base_url,
                key,
                expected_type,
            } => {
                let url = format!(
                    "{}/{}",
                    base_url.trim_end_matches('/'),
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
    }
}
