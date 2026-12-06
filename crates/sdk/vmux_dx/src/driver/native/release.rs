use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;

use super::Native;
use crate::Result;
use crate::temporary::Temporary;

impl Native {
    pub(super) fn workspace_version(&self) -> Result<String> {
        let manifest: toml::Table =
            fs::read_to_string(self.checkout.root.join("Cargo.toml"))?.parse()?;
        Ok(manifest
            .get("workspace")
            .and_then(|value| value.get("package"))
            .and_then(|value| value.get("version"))
            .and_then(toml::Value::as_str)
            .ok_or("Missing workspace version")?
            .into())
    }

    pub fn nightly(&self, args: &[OsString]) -> Result<()> {
        if args.len() != 4 {
            return Err("nightly-version requires base, date, run number, and attempt".into());
        }
        let base = args[0].to_str().ok_or("Invalid base version")?;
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
        let date = args[1].to_str().ok_or("Invalid nightly date")?;
        if date.len() != 8 || !date.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("Nightly date must be YYYYMMDD".into());
        }
        let mut counters = Vec::new();
        for arg in &args[2..] {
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

    pub fn release_artifacts(&self, version: &str) -> Result<()> {
        let values = self.artifact_values(version)?;
        let mut output = String::new();
        for (key, value) in values {
            output.push_str(&format!("{key}={value}\n"));
        }
        print!("{output}");
        if let Some(path) = self.environment.get("GITHUB_OUTPUT") {
            fs::OpenOptions::new()
                .append(true)
                .open(path)?
                .write_all(output.as_bytes())?;
        }
        Ok(())
    }

    fn artifact_values(&self, version: &str) -> Result<std::collections::BTreeMap<String, String>> {
        if version.is_empty()
            || !version
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'))
        {
            return Err("Invalid release version".into());
        }
        let repository = self
            .get("VMUX_RELEASE_REPOSITORY", "vmux-ai/vmux")
            .to_string_lossy()
            .into_owned();
        let tag = format!("v{version}");
        let base = format!("https://github.com/{repository}/releases/download/{tag}");
        let dmg = format!("Vmux_{version}_aarch64.dmg");
        let binaries = format!("vmux-v{version}-aarch64-apple-darwin.tar.gz");
        let app = format!("Vmux-v{version}-aarch64-apple-darwin.app.tar.gz");
        let cli = format!("vmux-cli-v{version}-aarch64-apple-darwin.tar.gz");
        let mut values = std::collections::BTreeMap::new();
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

    pub fn release_metadata(&self, check: bool) -> Result<()> {
        let version = self.workspace_version()?;
        let values = self.artifact_values(&version)?;
        let tag = &values["VMUX_RELEASE_TAG"];
        let found = self.fetch_release_assets(tag, &values)?;
        let digest = found[values["VMUX_DMG_NAME"].as_str()]
            .get("digest")
            .and_then(serde_json::Value::as_str)
            .ok_or("Missing DMG digest")?;
        let checksum = digest.strip_prefix("sha256:").ok_or("Invalid DMG digest")?;
        if checksum.len() != 64 || !checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Invalid DMG checksum".into());
        }
        let temporary = Temporary::create(&std::env::temp_dir(), "vmux-release-metadata")?;
        let signature = self.download_release_signature(
            tag,
            &values["VMUX_APP_SIGNATURE_NAME"],
            temporary.path(),
            "Empty update signature",
        )?;
        let cli_signature = self.download_release_signature(
            tag,
            &values["VMUX_CLI_SIGNATURE_NAME"],
            temporary.path(),
            "Empty CLI update signature",
        )?;
        self.apply_release_metadata(
            &version,
            &values,
            &found,
            checksum,
            signature,
            cli_signature,
            check,
        )
    }

    fn fetch_release_assets(
        &self,
        tag: &str,
        values: &std::collections::BTreeMap<String, String>,
    ) -> Result<std::collections::BTreeMap<String, serde_json::Value>> {
        let release: serde_json::Value = serde_json::from_slice(&self.output(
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
            .and_then(serde_json::Value::as_array)
            .ok_or("Missing release assets")?;
        let mut found = std::collections::BTreeMap::new();
        for asset in assets {
            let name = asset
                .get("name")
                .and_then(serde_json::Value::as_str)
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

    fn download_release_signature(
        &self,
        tag: &str,
        pattern: &str,
        dir: &std::path::Path,
        empty_error: &str,
    ) -> Result<String> {
        self.run_command(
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
        let signature = fs::read_to_string(dir.join(pattern))?;
        if signature.trim().is_empty() {
            return Err(empty_error.into());
        }
        Ok(signature)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_release_metadata(
        &self,
        version: &str,
        values: &std::collections::BTreeMap<String, String>,
        found: &std::collections::BTreeMap<String, serde_json::Value>,
        checksum: &str,
        signature: String,
        cli_signature: String,
        check: bool,
    ) -> Result<()> {
        let tag = &values["VMUX_RELEASE_TAG"];
        let config = crate::project_config::DxProjectConfig::load(&self.checkout.root).ok();
        let manifest_rel = config
            .as_ref()
            .and_then(|cfg| cfg.packaging.as_ref())
            .and_then(|pkg| pkg.update_manifest.as_deref())
            .unwrap_or("updates.json");
        let manifest_path = self.checkout.root.join(manifest_rel);
        let mut manifest: serde_json::Value = serde_json::from_slice(&fs::read(&manifest_path)?)?;
        let original_manifest = manifest.clone();
        let date = if manifest.get("version").and_then(serde_json::Value::as_str) == Some(tag) {
            manifest
                .get("pub_date")
                .and_then(serde_json::Value::as_str)
                .filter(|value| !value.is_empty())
                .map(String::from)
        } else {
            None
        };
        let date = match date {
            Some(date) => date,
            None => found[values["VMUX_APP_ARCHIVE_NAME"].as_str()]
                .get("createdAt")
                .and_then(serde_json::Value::as_str)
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
        let cask_path = self.checkout.root.join(cask_rel);
        let cask = fs::read_to_string(&cask_path)?;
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
        fs::write(cask_path, updated)?;
        fs::write(
            manifest_path,
            format!("{}\n", serde_json::to_string_pretty(&manifest)?),
        )?;
        Ok(())
    }
}
