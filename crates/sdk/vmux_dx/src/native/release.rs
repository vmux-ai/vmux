use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;
use vmux_job::Job;
use vmux_path::{AtomicFile, BoundedFile};

use super::{Native, NativeCommand};
use crate::Result;
use crate::fs_jobs::OpenAppend;
use crate::project_config::DxProjectConfig;
use crate::temporary::Temporary;

const MAX_RELEASE_FILE_BYTES: u64 = 4 * 1024 * 1024;

pub(crate) struct WorkspaceRelease(pub(crate) Native);

impl WorkspaceRelease {
    pub(crate) fn workspace_version(&self) -> Result<String> {
        let manifest: toml::Table = BoundedFile::read_following_symlinks_to_string(
            self.0.checkout.root.join("Cargo.toml"),
            MAX_RELEASE_FILE_BYTES,
        )?
        .parse()?;
        Ok(manifest
            .get("workspace")
            .and_then(|value| value.get("package"))
            .and_then(|value| value.get("version"))
            .and_then(toml::Value::as_str)
            .ok_or("Missing workspace version")?
            .into())
    }

    pub(crate) fn artifacts(&self, version: &str) -> Result<()> {
        let values = self.artifact_values(version)?;
        let mut output = String::new();
        for (key, value) in values {
            output.push_str(&format!("{key}={value}\n"));
        }
        print!("{output}");
        if let Some(path) = self.0.env_get("GITHUB_OUTPUT") {
            OpenAppend(PathBuf::from(path))
                .run()?
                .write_all(output.as_bytes())?;
        }
        Ok(())
    }

    fn artifact_values(&self, version: &str) -> Result<BTreeMap<String, String>> {
        if version.is_empty()
            || !version
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'))
        {
            return Err("Invalid release version".into());
        }
        let repository = self
            .0
            .get("VMUX_RELEASE_REPOSITORY", "vmux-ai/vmux")
            .to_string_lossy()
            .into_owned();
        let tag = format!("v{version}");
        let base = format!("https://github.com/{repository}/releases/download/{tag}");
        let dmg = format!("Vmux_{version}_aarch64.dmg");
        let binaries = format!("vmux-v{version}-aarch64-apple-darwin.tar.gz");
        let app = format!("Vmux-v{version}-aarch64-apple-darwin.app.tar.gz");
        let cli = format!("vmux-cli-v{version}-aarch64-apple-darwin.tar.gz");
        let mut values = BTreeMap::new();
        for (key, value) in [
            ("VMUX_RELEASE_VERSION", version.into()),
            ("VMUX_RELEASE_REPOSITORY", repository),
            ("VMUX_RELEASE_TAG", tag),
            ("VMUX_DMG_NAME", dmg.clone()),
            ("VMUX_BINARY_ARCHIVE_NAME", binaries),
            ("VMUX_APP_ARCHIVE_NAME", app.clone()),
            ("VMUX_APP_SIGNATURE_NAME", format!("{app}.sig")),
            ("VMUX_CLI_ARCHIVE_NAME", cli.clone()),
            ("VMUX_CLI_SIGNATURE_NAME", format!("{cli}.sig")),
            ("VMUX_CLI_URL", format!("{base}/{cli}")),
            ("VMUX_RELEASE_BASE_URL", base.clone()),
            ("VMUX_DMG_URL", format!("{base}/{dmg}")),
            ("VMUX_APP_URL", format!("{base}/{app}")),
        ] {
            values.insert(key.into(), value);
        }
        Ok(values)
    }
}

pub(crate) struct NightlyVersion(pub(crate) Vec<OsString>);

impl NightlyVersion {
    pub(crate) fn print(&self) -> Result<()> {
        if self.0.len() != 4 {
            return Err("nightly-version requires base, date, run number, and attempt".into());
        }
        let base = self.0[0].to_str().ok_or("Invalid base version")?;
        let parts = base.split('.').collect::<Vec<_>>();
        if parts.len() != 3 {
            return Err("Base version must be major.minor.patch".into());
        }
        let mut values = Vec::new();
        for part in parts {
            if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err("Invalid base version".into());
            }
            values.push(part.parse::<u64>()?);
        }
        let date = self.0[1].to_str().ok_or("Invalid nightly date")?;
        if date.len() != 8 || !date.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("Nightly date must be YYYYMMDD".into());
        }
        let mut counters = Vec::new();
        for arg in &self.0[2..] {
            let value = arg.to_str().ok_or("Invalid nightly counter")?;
            if value.is_empty()
                || !value.bytes().all(|byte| byte.is_ascii_digit())
                || value.len() > 1 && value.starts_with('0')
            {
                return Err("Nightly counters must be numeric without leading zeroes".into());
            }
            counters.push(value);
        }
        println!(
            "{}.{}.{}-nightly.{}.{}.{}",
            values[0],
            values[1],
            values[2].checked_add(1).ok_or("Version overflow")?,
            date,
            counters[0],
            counters[1]
        );
        Ok(())
    }
}

pub(crate) struct ReleaseMetadataUpdater(pub(crate) Native);

impl ReleaseMetadataUpdater {
    pub(crate) fn update(&self, check: bool) -> Result<()> {
        let release = WorkspaceRelease(self.0.clone());
        let version = release.workspace_version()?;
        let values = release.artifact_values(&version)?;
        let tag = &values["VMUX_RELEASE_TAG"];
        let assets = ReleaseAssets(self.0.clone());
        let found = assets.fetch(tag, &values)?;
        let digest = found[values["VMUX_DMG_NAME"].as_str()]
            .get("digest")
            .and_then(Value::as_str)
            .ok_or("Missing DMG digest")?;
        let checksum = digest.strip_prefix("sha256:").ok_or("Invalid DMG digest")?;
        if checksum.len() != 64 || !checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Invalid DMG checksum".into());
        }
        let temporary = Temporary::create(&std::env::temp_dir(), "vmux-release-metadata")?;
        let signature = assets.download_signature(
            tag,
            &values["VMUX_APP_SIGNATURE_NAME"],
            temporary.path(),
            "Empty update signature",
        )?;
        let cli_signature = assets.download_signature(
            tag,
            &values["VMUX_CLI_SIGNATURE_NAME"],
            temporary.path(),
            "Empty CLI update signature",
        )?;
        ReleaseMetadataFiles(self.0.clone()).apply(
            &version,
            &values,
            &found,
            checksum,
            signature,
            cli_signature,
            check,
        )
    }
}

struct ReleaseAssets(Native);

impl ReleaseAssets {
    fn fetch(
        &self,
        tag: &str,
        values: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, Value>> {
        let release: Value = serde_json::from_slice(&NativeCommand(self.0.clone()).output(
            "gh",
            &[
                OsStr::new("release"),
                OsStr::new("view"),
                OsStr::new(tag),
                OsStr::new("--json"),
                OsStr::new("isDraft,assets"),
            ],
        )?)?;
        let assets = release
            .get("assets")
            .and_then(Value::as_array)
            .ok_or("Missing release assets")?;
        let mut found = BTreeMap::new();
        for asset in assets {
            let name = asset
                .get("name")
                .and_then(Value::as_str)
                .ok_or("Missing release asset name")?;
            if found.insert(name.to_string(), asset.clone()).is_some() {
                return Err("Duplicate release asset".into());
            }
        }
        for key in [
            "VMUX_DMG_NAME",
            "VMUX_BINARY_ARCHIVE_NAME",
            "VMUX_APP_ARCHIVE_NAME",
            "VMUX_APP_SIGNATURE_NAME",
            "VMUX_CLI_ARCHIVE_NAME",
            "VMUX_CLI_SIGNATURE_NAME",
        ] {
            if !found.contains_key(values[key].as_str()) {
                return Err(format!("Release is missing {}", values[key]).into());
            }
        }
        Ok(found)
    }

    fn download_signature(
        &self,
        tag: &str,
        pattern: &str,
        dir: &Path,
        empty_error: &str,
    ) -> Result<String> {
        NativeCommand(self.0.clone()).run(
            "gh",
            &[
                OsStr::new("release"),
                OsStr::new("download"),
                OsStr::new(tag),
                OsStr::new("--pattern"),
                OsStr::new(pattern),
                OsStr::new("--dir"),
                dir.as_os_str(),
            ],
        )?;
        let signature = BoundedFile::read_following_symlinks_to_string(
            dir.join(pattern),
            MAX_RELEASE_FILE_BYTES,
        )?;
        if signature.trim().is_empty() {
            return Err(empty_error.into());
        }
        Ok(signature)
    }
}

struct ReleaseMetadataFiles(Native);

impl ReleaseMetadataFiles {
    #[allow(clippy::too_many_arguments)]
    fn apply(
        &self,
        version: &str,
        values: &BTreeMap<String, String>,
        found: &BTreeMap<String, Value>,
        checksum: &str,
        signature: String,
        cli_signature: String,
        check: bool,
    ) -> Result<()> {
        let tag = &values["VMUX_RELEASE_TAG"];
        let config = DxProjectConfig::load(&self.0.checkout.root).ok();
        let manifest_rel = config
            .as_ref()
            .and_then(|cfg| cfg.packaging.as_ref())
            .and_then(|pkg| pkg.update_manifest.as_deref())
            .unwrap_or("updates.json");
        let manifest_path = self.0.checkout.root.join(manifest_rel);
        let manifest_bytes =
            BoundedFile::read_following_symlinks(&manifest_path, MAX_RELEASE_FILE_BYTES)?;
        let mut manifest: Value = serde_json::from_slice(&manifest_bytes)?;
        let original_manifest = manifest.clone();
        let date = if manifest.get("version").and_then(Value::as_str) == Some(tag) {
            manifest
                .get("pub_date")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(String::from)
        } else {
            None
        };
        let date = match date {
            Some(date) => date,
            None => found[values["VMUX_APP_ARCHIVE_NAME"].as_str()]
                .get("createdAt")
                .and_then(Value::as_str)
                .ok_or("Missing app asset date")?
                .into(),
        };
        manifest["version"] = tag.clone().into();
        manifest["pub_date"] = date.into();
        manifest["platforms"]["macos-aarch64"]["url"] = values["VMUX_APP_URL"].clone().into();
        manifest["platforms"]["macos-aarch64"]["signature"] = signature.into();
        manifest["platforms"]["macos-aarch64"]["format"] = "app".into();
        manifest["cli"]["macos-aarch64"]["url"] = values["VMUX_CLI_URL"].clone().into();
        manifest["cli"]["macos-aarch64"]["signature"] = cli_signature.into();
        manifest["downloads"]["macos-aarch64"]["url"] = values["VMUX_DMG_URL"].clone().into();
        manifest["downloads"]["macos-aarch64"]["filename"] = values["VMUX_DMG_NAME"].clone().into();
        let cask_rel = config
            .as_ref()
            .and_then(|cfg| cfg.packaging.as_ref())
            .and_then(|pkg| pkg.homebrew_cask.as_deref())
            .unwrap_or("Casks/app.rb");
        let cask_path = self.0.checkout.root.join(cask_rel);
        let cask =
            BoundedFile::read_following_symlinks_to_string(&cask_path, MAX_RELEASE_FILE_BYTES)?;
        let mut updated = String::new();
        for line in cask.lines() {
            if line.starts_with("  version ") {
                updated.push_str(&format!("  version \"{version}\"\n"));
            } else if line.starts_with("  sha256 ") {
                updated.push_str(&format!("  sha256 \"{checksum}\"\n"));
            } else if line.starts_with("  url ") {
                updated.push_str(&format!("  url \"{}\"\n", values["VMUX_DMG_URL"]));
            } else {
                updated.push_str(line);
                updated.push('\n');
            }
        }
        if check {
            if manifest != original_manifest || updated != cask {
                return Err(
                    "Release metadata differs; run vmux internal update-release-metadata".into(),
                );
            }
            return Ok(());
        }
        AtomicFile::write(&cask_path, updated.as_bytes())?;
        AtomicFile::write(
            &manifest_path,
            format!("{}\n", serde_json::to_string_pretty(&manifest)?).as_bytes(),
        )?;
        Ok(())
    }
}
