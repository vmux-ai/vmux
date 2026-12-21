use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::Result;
use crate::demo::publish::{DemoCdnManifest, R2Credentials, SigV4Signer};
use crate::demo::sync::RecordedDemo;

use super::media::MediaStore;

pub(crate) struct PublishStore;

impl PublishStore {
    pub(crate) fn credentials_from_env(
        default_bucket: &str,
        default_media_base: &str,
    ) -> Result<R2Credentials> {
        let account_id = std::env::var("VMUX_MEDIA_R2_ACCOUNT_ID")
            .or_else(|_| std::env::var("CLOUDFLARE_ACCOUNT_ID"))
            .map_err(|_| "missing VMUX_MEDIA_R2_ACCOUNT_ID (or CLOUDFLARE_ACCOUNT_ID)")?;
        let access_key_id = std::env::var("VMUX_MEDIA_R2_ACCESS_KEY_ID")
            .map_err(|_| "missing VMUX_MEDIA_R2_ACCESS_KEY_ID")?;
        let secret_access_key = std::env::var("VMUX_MEDIA_R2_SECRET_ACCESS_KEY")
            .map_err(|_| "missing VMUX_MEDIA_R2_SECRET_ACCESS_KEY")?;
        let bucket = std::env::var("VMUX_MEDIA_R2_BUCKET")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| default_bucket.to_owned());
        let media_base_url = std::env::var("VMUX_MEDIA_BASE_URL")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| default_media_base.to_owned());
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

    pub(crate) fn publish_manifest(
        manifest_path: &Path,
        demos_ron_path: &Path,
        creds: &R2Credentials,
        fingerprints: &BTreeMap<String, String>,
    ) -> Result<()> {
        let raw = vmux_path::BoundedFile::read_regular_to_string(manifest_path, 4 * 1024 * 1024)?;
        let mut entries: Vec<RecordedDemo> = serde_json::from_str(&raw)?;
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
            let mp4_sha = SigV4Signer::sha256_hex(&mp4_bytes);
            if !entry.mp4_sha256.is_empty() && mp4_sha != entry.mp4_sha256 {
                return Err(format!(
                    "[{}] sha256 mismatch: manifest={} file={}",
                    entry.slug, entry.mp4_sha256, mp4_sha
                )
                .into());
            }
            Self::upload_object(creds, &mp4, &entry.r2_key, "video/mp4", &mp4_sha)?;
            let jpg_bytes = vmux_path::BoundedFile::read_regular(&jpg, 32 * 1024 * 1024)?;
            let jpg_sha = SigV4Signer::sha256_hex(&jpg_bytes);
            Self::upload_object(creds, &jpg, &entry.poster_r2_key, "image/jpeg", &jpg_sha)?;
            Self::verify_object(&creds.media_base_url, &entry.r2_key, "video/mp4")?;
            Self::verify_object(&creds.media_base_url, &entry.poster_r2_key, "image/jpeg")?;
            println!(
                "  [publish] {} -> {} & {} verified live",
                entry.slug, entry.r2_key, entry.poster_r2_key
            );
        }
        MediaStore::sync_demos_ron(demos_ron_path, &entries)?;
        println!(
            "Published {} demo(s) to R2 and synced {}",
            entries.len(),
            demos_ron_path.display()
        );
        Ok(())
    }

    pub(crate) fn verify_cdn(demos_ron_path: &Path) -> Result<()> {
        let raw = vmux_path::BoundedFile::read_regular_to_string(demos_ron_path, 4 * 1024 * 1024)?;
        let manifest = DemoCdnManifest::parse_demos_ron(&raw)?;
        let mut failures = Vec::new();
        for (key, content_type) in &manifest.assets {
            if let Err(err) = Self::verify_object(&manifest.media_base_url, key, content_type) {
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

    fn upload_object(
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
        let signed = SigV4Signer(creds).sign_put(key, content_type, sha256, &amz_date);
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

    fn verify_object(base_url: &str, key: &str, expected_type: &str) -> Result<()> {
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
