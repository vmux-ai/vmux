use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::PathBuf;

use serde_json::Value;
use vmux_path::{AtomicPublication, BoundedSymlink};

use super::{Native, NativeEnvValue, NativeOutput, NativeRun};
use crate::Result;
use crate::fs_jobs::OpenAppend;
use crate::project_config::ProjectConfig;
use crate::temporary::Temporary;

const MAX_RELEASE_FILE_BYTES: u64 = 4 * 1024 * 1024;

pub(crate) struct WorkspaceRelease {
    pub(crate) version: String,
    pub(crate) values: BTreeMap<String, String>,
}

impl TryFrom<&Native> for WorkspaceRelease {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        let manifest: toml::Table = String::try_from(BoundedSymlink(
            (native.checkout.root.join("Cargo.toml")).as_ref(),
            MAX_RELEASE_FILE_BYTES,
        ))?
        .parse()?;
        let version = manifest
            .get("workspace")
            .and_then(|value| value.get("package"))
            .and_then(|value| value.get("version"))
            .and_then(toml::Value::as_str)
            .ok_or("Missing workspace version")?
            .into();
        Ok(Self {
            version,
            values: BTreeMap::new(),
        })
    }
}

impl TryFrom<(&Native, &str)> for WorkspaceRelease {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, version): (&Native, &str)) -> Result<Self> {
        if version.is_empty()
            || !version
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'))
        {
            return Err("Invalid release version".into());
        }
        let repository = NativeEnvValue::from((native, "VMUX_RELEASE_REPOSITORY"))
            .0
            .unwrap_or_else(|| OsString::from("vmux-ai/vmux"))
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
        Ok(Self {
            version: version.into(),
            values,
        })
    }
}

impl TryFrom<(Native, &str)> for WorkspaceRelease {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, version): (Native, &str)) -> Result<Self> {
        let release = Self::try_from((&native, version))?;
        let mut output = String::new();
        for (key, value) in &release.values {
            output.push_str(&format!("{key}={value}\n"));
        }
        print!("{output}");
        if let Some(path) = NativeEnvValue::from((&native, "GITHUB_OUTPUT")).0 {
            OpenAppend::try_from(PathBuf::from(path))?
                .0
                .write_all(output.as_bytes())?;
        }
        Ok(release)
    }
}

pub(crate) struct NightlyVersion;

impl TryFrom<&[OsString]> for NightlyVersion {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(args: &[OsString]) -> Result<Self> {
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
        Ok(Self)
    }
}

pub(crate) struct ReleaseMetadataUpdater;

impl TryFrom<(&Native, bool)> for ReleaseMetadataUpdater {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, check): (&Native, bool)) -> Result<Self> {
        let version = WorkspaceRelease::try_from(native)?.version;
        let values = WorkspaceRelease::try_from((native, version.as_str()))?.values;
        let tag = &values["VMUX_RELEASE_TAG"];
        let assets = ReleaseAssets::try_from((native, tag.as_str(), &values))?;
        ReleaseMetadataFiles::try_from((native, version.as_str(), &values, &assets, check))?;
        Ok(Self)
    }
}

struct ReleaseAssets {
    found: BTreeMap<String, Value>,
    checksum: String,
    signature: String,
    cli_signature: String,
}

impl TryFrom<(&Native, &str, &BTreeMap<String, String>)> for ReleaseAssets {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, tag, values): (&Native, &str, &BTreeMap<String, String>)) -> Result<Self> {
        let release: Value = serde_json::from_slice(
            &NativeOutput::try_from((
                native,
                OsStr::new("gh"),
                [
                    OsStr::new("release"),
                    OsStr::new("view"),
                    OsStr::new(tag),
                    OsStr::new("--json"),
                    OsStr::new("isDraft,assets"),
                ]
                .as_slice(),
            ))?
            .0,
        )?;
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
        let digest = found[values["VMUX_DMG_NAME"].as_str()]
            .get("digest")
            .and_then(Value::as_str)
            .ok_or("Missing DMG digest")?;
        let checksum = digest
            .strip_prefix("sha256:")
            .ok_or("Invalid DMG digest")?
            .to_owned();
        if checksum.len() != 64 || !checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Invalid DMG checksum".into());
        }
        let temporary = Temporary::try_from((&env::temp_dir(), "vmux-release-metadata"))?;
        let mut signatures = Vec::with_capacity(2);
        for (key, empty_error) in [
            ("VMUX_APP_SIGNATURE_NAME", "Empty update signature"),
            ("VMUX_CLI_SIGNATURE_NAME", "Empty CLI update signature"),
        ] {
            let pattern = &values[key];
            NativeRun::try_from((
                native,
                OsStr::new("gh"),
                [
                    OsStr::new("release"),
                    OsStr::new("download"),
                    OsStr::new(tag),
                    OsStr::new("--pattern"),
                    OsStr::new(pattern),
                    OsStr::new("--dir"),
                    temporary.path.as_os_str(),
                ]
                .as_slice(),
            ))?;
            let signature = String::try_from(BoundedSymlink(
                (temporary.path.join(pattern)).as_ref(),
                MAX_RELEASE_FILE_BYTES,
            ))?;
            if signature.trim().is_empty() {
                return Err(empty_error.into());
            }
            signatures.push(signature);
        }
        let cli_signature = signatures.pop().ok_or("Missing downloaded CLI signature")?;
        let signature = signatures.pop().ok_or("Missing downloaded app signature")?;
        Ok(Self {
            found,
            checksum,
            signature,
            cli_signature,
        })
    }
}

struct ReleaseMetadataFiles;

impl
    TryFrom<(
        &Native,
        &str,
        &BTreeMap<String, String>,
        &ReleaseAssets,
        bool,
    )> for ReleaseMetadataFiles
{
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (native, version, values, assets, check): (
            &Native,
            &str,
            &BTreeMap<String, String>,
            &ReleaseAssets,
            bool,
        ),
    ) -> Result<Self> {
        let tag = &values["VMUX_RELEASE_TAG"];
        let config = ProjectConfig::try_from(&native.checkout.root).ok();
        let manifest_rel = config
            .as_ref()
            .and_then(|cfg| cfg.packaging.as_ref())
            .and_then(|pkg| pkg.update_manifest.as_deref())
            .unwrap_or("updates.json");
        let manifest_path = native.checkout.root.join(manifest_rel);
        let manifest_bytes = Vec::<u8>::try_from(BoundedSymlink(
            manifest_path.as_ref(),
            MAX_RELEASE_FILE_BYTES,
        ))?;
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
            None => assets.found[values["VMUX_APP_ARCHIVE_NAME"].as_str()]
                .get("createdAt")
                .and_then(Value::as_str)
                .ok_or("Missing app asset date")?
                .into(),
        };
        manifest["version"] = tag.clone().into();
        manifest["pub_date"] = date.into();
        manifest["platforms"]["macos-aarch64"]["url"] = values["VMUX_APP_URL"].clone().into();
        manifest["platforms"]["macos-aarch64"]["signature"] = assets.signature.clone().into();
        manifest["platforms"]["macos-aarch64"]["format"] = "app".into();
        manifest["cli"]["macos-aarch64"]["url"] = values["VMUX_CLI_URL"].clone().into();
        manifest["cli"]["macos-aarch64"]["signature"] = assets.cli_signature.clone().into();
        manifest["downloads"]["macos-aarch64"]["url"] = values["VMUX_DMG_URL"].clone().into();
        manifest["downloads"]["macos-aarch64"]["filename"] = values["VMUX_DMG_NAME"].clone().into();
        let cask_rel = config
            .as_ref()
            .and_then(|cfg| cfg.packaging.as_ref())
            .and_then(|pkg| pkg.homebrew_cask.as_deref())
            .unwrap_or("Casks/app.rb");
        let cask_path = native.checkout.root.join(cask_rel);
        let cask = String::try_from(BoundedSymlink(cask_path.as_ref(), MAX_RELEASE_FILE_BYTES))?;
        let mut updated = String::new();
        for line in cask.lines() {
            if line.starts_with("  version ") {
                updated.push_str(&format!("  version \"{version}\"\n"));
            } else if line.starts_with("  sha256 ") {
                updated.push_str(&format!("  sha256 \"{}\"\n", assets.checksum));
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
            return Ok(Self);
        }
        AtomicPublication::from((cask_path.as_ref(), updated.as_bytes())).result?;
        AtomicPublication::from((
            manifest_path.as_ref(),
            format!("{}\n", serde_json::to_string_pretty(&manifest)?).as_bytes(),
        ))
        .result?;
        Ok(Self)
    }
}
