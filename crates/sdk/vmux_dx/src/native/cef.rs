use std::error::Error;
use std::ffi::{OsStr, OsString};
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};
use std::result;

use sha2::{Digest, Sha256};
use vmux_path::{AtomicPublication, BoundedSymlink};

use super::cache::DirectoryFiles;
use super::dependencies::{CargoEnvironment, DownloadedTool};
use super::{
    Native, NativeCargo, NativeChecksum, NativeCopy, NativeEnvValue, NativeHome, NativeRun,
    NativeText,
};
use crate::Result;
use crate::environment::EnvVar;
use crate::fs_jobs::{CreateDir, CreateDirAll, ReadMetadata, ReadSymlinkMetadata, Rename};
use crate::platform::Host;
use crate::project_config::ProjectConfig;
use crate::target_lock::TargetLock;
use crate::temporary::Temporary;

const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) struct CefManifest(pub(crate) Native);

pub(crate) struct CefManifestValue(pub(crate) String);

impl TryFrom<(&Native, &str)> for CefManifestValue {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, key): (&Native, &str)) -> Result<Self> {
        let manifest_path = ProjectConfig::try_from(&native.checkout.root)
            .ok()
            .and_then(|config| {
                config
                    .packaging
                    .as_ref()
                    .and_then(|pkg| pkg.cef.as_ref())
                    .map(|cef| cef.manifest_path.clone())
            })
            .unwrap_or_else(|| "cef/manifest.toml".into());
        let table: toml::Table = String::try_from(BoundedSymlink(
            (native.checkout.root.join(manifest_path)).as_ref(),
            MAX_MANIFEST_BYTES,
        ))?
        .parse()?;
        match table.get(key) {
            Some(toml::Value::String(value)) => Ok(Self(value.clone())),
            Some(toml::Value::Integer(value)) => Ok(Self(value.to_string())),
            _ => Err(format!("Missing CEF manifest value: {key}").into()),
        }
    }
}

impl TryFrom<&CefManifest> for PathBuf {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(manifest: &CefManifest) -> Result<Self> {
        let fallback = NativeHome::try_from(&manifest.0)?
            .0
            .join(".local/share/Chromium Embedded Framework.framework");
        Ok(Self::from(
            NativeEnvValue::from((&manifest.0, "CEF_FRAMEWORK_DIR"))
                .0
                .unwrap_or_else(|| fallback.into_os_string()),
        ))
    }
}

impl TryFrom<(&Native, &Path)> for CefManifest {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, framework): (&Native, &Path)) -> Result<Self> {
        let binary = framework.join("Chromium Embedded Framework");
        if !crate::platform::ExecutableFile::from(&ReadMetadata::try_from(binary.clone())?.0).0 {
            return Err("CEF framework binary is not executable".into());
        }
        let version = CefManifestValue::try_from((native, "cef_version"))?.0;
        let numbers = version
            .split('.')
            .map(str::parse::<u64>)
            .collect::<result::Result<Vec<_>, _>>()?;
        if numbers.len() != 3 {
            return Err("Invalid CEF version".into());
        }
        let expected = format!("{}.0.{}", numbers[0] * 10 + numbers[1], numbers[2]);
        let architectures = NativeText::try_from((
            native,
            OsStr::new("lipo"),
            [OsStr::new("-archs"), binary.as_os_str()].as_slice(),
        ))?
        .0;
        if !architectures.split_whitespace().any(|arch| arch == "arm64") {
            return Err("CEF framework is not ARM64".into());
        }
        let libraries = NativeText::try_from((
            native,
            OsStr::new("otool"),
            [OsStr::new("-L"), binary.as_os_str()].as_slice(),
        ))?
        .0;
        let actual = libraries
            .split("compatibility version ")
            .nth(1)
            .and_then(|value| value.split(',').next());
        if actual != Some(expected.as_str()) {
            return Err(format!("CEF version mismatch: expected {expected}").into());
        }
        let exports = NativeText::try_from((
            native,
            OsStr::new("nm"),
            [OsStr::new("-gU"), binary.as_os_str()].as_slice(),
        ))?
        .0;
        if !exports
            .lines()
            .any(|line| line.split_whitespace().last() == Some("_cef_set_os_crypt_keys"))
        {
            return Err("CEF does not export cef_set_os_crypt_keys".into());
        }
        Ok(Self(native.clone()))
    }
}

pub(crate) struct CefInstaller;

impl TryFrom<&Native> for CefInstaller {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        let destination = PathBuf::try_from(&CefManifest(native.clone()))?;
        if Host::IS_MACOS {
            MacosCefInstaller::try_from((native, destination.as_path()))?;
        } else {
            ExportCefInstaller::try_from((native, destination.as_path()))?;
        }
        Ok(Self)
    }
}

struct MacosCefInstaller(());

impl TryFrom<(&Native, &Path)> for MacosCefInstaller {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, destination): (&Native, &Path)) -> Result<Self> {
        if !Host::IS_MACOS_ARM64 {
            return Err("Custom CEF is published only for macOS ARM64".into());
        }
        if CefManifest::try_from((native, destination)).is_ok() {
            return Ok(Self(()));
        }
        let parent = destination
            .parent()
            .ok_or("Missing CEF destination parent")?;
        CreateDirAll::try_from(parent.to_path_buf())?;
        let _lock = TargetLock::try_from((&native.checkout.root, parent))?;
        if CefManifest::try_from((native, destination)).is_ok() {
            return Ok(Self(()));
        }
        let expected = CefManifestValue::try_from((native, "artifact_sha256"))?.0;
        if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("CEF archive requires a pinned SHA-256 checksum".into());
        }
        let temporary = Temporary::try_from((parent, ".vmux-cef"))?;
        let name = CefManifestValue::try_from((native, "artifact_name"))?.0;
        let archive = temporary.path.join(&name);
        if let Some(source) = NativeEnvValue::from((native, "VMUX_CEF_ARCHIVE")).0 {
            NativeCopy::try_from((Path::new(&source), archive.as_path()))?;
        } else {
            let default = format!(
                "https://github.com/{}/releases/download/{}/{}",
                CefManifestValue::try_from((native, "artifact_repository"))?.0,
                CefManifestValue::try_from((native, "artifact_tag"))?.0,
                name
            );
            let url = EnvVar::from((
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                "VMUX_CEF_URL",
            ))
            .0
            .map(OsStr::to_os_string)
            .unwrap_or_else(|| OsString::from(default));
            DownloadedTool::try_from((
                native,
                url.to_str().ok_or("Invalid CEF URL")?,
                archive.as_path(),
            ))?;
        }
        if NativeChecksum::try_from(archive.as_path())?.0 != expected {
            return Err("CEF archive checksum mismatch".into());
        }
        let extracted = temporary.path.join("extracted");
        CreateDir::try_from(extracted.clone())?;
        NativeRun::try_from((
            native,
            OsStr::new("tar"),
            [
                OsStr::new("-xzf"),
                archive.as_os_str(),
                OsStr::new("-C"),
                extracted.as_os_str(),
            ]
            .as_slice(),
        ))?;
        let framework = extracted.join("Chromium Embedded Framework.framework");
        CefManifest::try_from((native, framework.as_path()))?;
        FrameworkSwap::try_from((framework.as_path(), destination))?;
        Ok(Self(()))
    }
}

struct ExportCefInstaller(());

impl TryFrom<(&Native, &Path)> for ExportCefInstaller {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, destination): (&Native, &Path)) -> Result<Self> {
        let lock: toml::Table = String::try_from(BoundedSymlink(
            (native.checkout.root.join("Cargo.lock")).as_ref(),
            MAX_MANIFEST_BYTES,
        ))?
        .parse()?;
        let packages = lock
            .get("package")
            .and_then(toml::Value::as_array)
            .ok_or("Missing Cargo packages")?;
        let mut version = None;
        for package in packages {
            if package.get("name").and_then(toml::Value::as_str) == Some("cef") {
                version = package.get("version").and_then(toml::Value::as_str);
                break;
            }
        }
        let version = version.ok_or("Missing CEF version in lockfile")?;
        let cargo_bin = EnvVar::from((
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "CARGO_BIN",
        ))
        .0
        .map(OsStr::to_os_string)
        .unwrap_or_else(|| OsString::from("cargo"));
        let export_spec = format!("export-cef-dir@{version}");
        NativeRun::try_from((
            native,
            cargo_bin.as_os_str(),
            [
                OsStr::new("install"),
                OsStr::new(&export_spec),
                OsStr::new("--force"),
            ]
            .as_slice(),
        ))?;
        let parent = destination
            .parent()
            .ok_or("Missing CEF destination parent")?;
        let export_bin = EnvVar::from((
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "EXPORT_CEF_BIN",
        ))
        .0
        .map(OsStr::to_os_string)
        .unwrap_or_else(|| OsString::from("export-cef-dir"));
        NativeRun::try_from((
            native,
            export_bin.as_os_str(),
            [OsStr::new("--force"), parent.as_os_str()].as_slice(),
        ))?;
        Ok(Self(()))
    }
}

pub(crate) struct CefHelper;

impl TryFrom<&Native> for CefHelper {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        let config = ProjectConfig::try_from(&native.checkout.root)?;
        let Some(cef) = config.packaging.and_then(|pkg| pkg.cef) else {
            return Ok(Self);
        };
        CargoEnvironment::try_from(native)?;
        let installed = PathBuf::try_from(&CefManifest(native.clone()))?
            .join("Libraries")
            .join(&cef.helper_bin);
        let home = NativeHome::try_from(native)?.0;
        let xdg_cache = NativeEnvValue::from((native, "XDG_CACHE_HOME"))
            .0
            .map(PathBuf::from);
        let cache = PathBuf::from(
            EnvVar::from((
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                "VMUX_CEF_HELPER_CACHE",
            ))
            .0
            .map(OsStr::to_os_string)
            .unwrap_or_else(|| {
                OsString::from(
                    crate::platform::CefHelperCacheDir::from((
                        home.as_path(),
                        xdg_cache.as_deref(),
                    ))
                    .0,
                )
            }),
        );
        CreateDirAll::try_from(cache.clone())?;
        let _lock = TargetLock::try_from((&native.checkout.root, &cache))?;
        let fingerprint =
            HelperFingerprint::try_from((native, cef.fingerprint_patches.as_slice()))?.0;
        let stamp = installed.with_file_name(format!(".vmux-{}.fingerprint", cef.helper_bin));
        if installed.is_file()
            && String::try_from(BoundedSymlink(stamp.as_ref(), 4096))
                .is_ok_and(|value| value.trim() == fingerprint)
        {
            return Ok(Self);
        }
        let cached = cache.join(&fingerprint).join(&cef.helper_bin);
        if !cached.is_file() {
            let mut args = vec![
                OsString::from("build"),
                "-p".into(),
                cef.helper_package.clone().into(),
                "--bin".into(),
                cef.helper_bin.clone().into(),
                "--no-default-features".into(),
            ];
            if let Some(features) = &cef.helper_dev_features {
                args.extend(["--features".into(), features.clone().into()]);
            }
            <()>::try_from(NativeCargo::Cargo(native.clone(), &args))?;
            let built = crate::repository::CheckoutDirectory::from((&native.checkout, "debug"))
                .0
                .join(&cef.helper_bin);
            if !crate::platform::ExecutableFile::from(&ReadMetadata::try_from(built.clone())?.0).0 {
                return Err("CEF helper build produced no executable".into());
            }
            let temporary = cached.with_extension("tmp");
            NativeCopy::try_from((built.as_path(), temporary.as_path()))?;
            Rename::try_from((temporary, cached.clone()))?;
        }
        let temporary = installed.with_extension("tmp");
        NativeCopy::try_from((cached.as_path(), temporary.as_path()))?;
        crate::platform::PermissionsModeSet::try_from((temporary.as_ref(), 0o755))
            .map(|value| value.0)?;
        Rename::try_from((temporary, installed.clone()))?;
        AtomicPublication::from((stamp.as_ref(), format!("{fingerprint}\n").as_bytes())).result?;
        Ok(Self)
    }
}

struct HelperFingerprint(String);

impl TryFrom<(&Native, &[String])> for HelperFingerprint {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, patches): (&Native, &[String])) -> Result<Self> {
        let mut paths = vec![
            native.checkout.root.join("Cargo.toml"),
            native.checkout.root.join("Cargo.lock"),
        ];
        for name in patches {
            let direct = native.checkout.root.join(name);
            let path = if direct.exists() {
                direct
            } else {
                native.checkout.root.join("patches").join(name)
            };
            paths.extend(DirectoryFiles::try_from(path.as_path())?.0);
        }
        paths.sort();
        let rustc = EnvVar::from((
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "RUSTC",
        ))
        .0
        .map(OsStr::to_os_string)
        .unwrap_or_else(|| OsString::from("rustc"));
        let mut bytes = Vec::new();
        bytes.extend(
            NativeText::try_from((native, rustc.as_os_str(), [OsStr::new("-vV")].as_slice()))?
                .0
                .bytes(),
        );
        for path in paths {
            bytes.extend(NativeChecksum::try_from(path.as_path())?.0.bytes());
        }
        for key in [
            "RUSTFLAGS",
            "CARGO_ENCODED_RUSTFLAGS",
            "CARGO_BUILD_TARGET",
            "MACOSX_DEPLOYMENT_TARGET",
            "VMUX_CEF_SDK_CACHE",
            "RUSTC_WRAPPER",
        ] {
            bytes.extend(
                EnvVar::from((
                    &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                    key,
                ))
                .0
                .map(OsStr::to_os_string)
                .unwrap_or_else(|| OsString::from(""))
                .as_encoded_bytes(),
            );
        }
        Ok(Self(format!("{:x}", Sha256::digest(bytes))))
    }
}

struct FrameworkSwap(());

impl TryFrom<(&Path, &Path)> for FrameworkSwap {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((staged, destination): (&Path, &Path)) -> Result<Self> {
        let parent = destination
            .parent()
            .ok_or("Missing CEF destination parent")?;
        if ReadSymlinkMetadata::try_from(destination.to_path_buf()).is_err() {
            Rename::try_from((staged.to_path_buf(), destination.to_path_buf()))?;
            return Ok(Self(()));
        }
        let backup_root = Temporary::try_from((parent, ".vmux-cef-backup"))?;
        let backup = backup_root.path.join("previous");
        Rename::try_from((destination.to_path_buf(), backup.clone()))?;
        if let Err(error) = Rename::try_from((staged.to_path_buf(), destination.to_path_buf())) {
            let _ = Rename::try_from((backup, destination.to_path_buf()));
            return Err(error.into());
        }
        Ok(Self(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framework_swap_replaces_existing_bundle_and_cleans_up_backup() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory
            .path()
            .join("Chromium Embedded Framework.framework");
        fs::create_dir_all(&destination).unwrap();
        fs::write(destination.join("marker"), b"old").unwrap();

        let staging = Temporary::try_from((directory.path(), ".vmux-cef")).unwrap();
        let staged = staging.path.join("Chromium Embedded Framework.framework");
        fs::create_dir_all(&staged).unwrap();
        fs::write(staged.join("marker"), b"new").unwrap();

        FrameworkSwap::try_from((staged.as_path(), destination.as_path())).unwrap();

        assert_eq!(fs::read(destination.join("marker")).unwrap(), b"new");
        let backups = fs::read_dir(directory.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with(".vmux-cef-backup"))
            })
            .count();
        assert_eq!(backups, 0);
    }

    #[test]
    fn framework_swap_restores_existing_bundle_when_replacement_fails() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory
            .path()
            .join("Chromium Embedded Framework.framework");
        fs::create_dir_all(&destination).unwrap();
        fs::write(destination.join("marker"), b"working").unwrap();

        let missing = directory.path().join("missing-staged-framework");
        let result = FrameworkSwap::try_from((missing.as_path(), destination.as_path()));

        assert!(result.is_err());
        assert_eq!(fs::read(destination.join("marker")).unwrap(), b"working");
    }
}
