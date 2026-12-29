use std::error::Error;
use std::ffi::{OsStr, OsString};
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};
use std::result;

use sha2::{Digest, Sha256};
use vmux_path::{AtomicFile, BoundedFile};

use super::cache::DirectoryFiles;
use super::dependencies::{CargoEnvironment, ToolProbe};
use super::{Native, NativeCargo, NativeCommand};
use crate::Result;
use crate::fs_jobs::{CreateDir, CreateDirAll, ReadMetadata, ReadSymlinkMetadata, Rename};
use crate::platform::Host;
use crate::project_config::DxProjectConfig;
use crate::target_lock::TargetLock;
use crate::temporary::Temporary;

const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) struct CefManifest(pub(crate) Native);

impl CefManifest {
    pub(crate) fn value(&self, key: &str) -> Result<String> {
        let manifest_path = DxProjectConfig::load(&self.0.checkout.root)
            .ok()
            .and_then(|config| {
                config
                    .packaging
                    .as_ref()
                    .and_then(|pkg| pkg.cef.as_ref())
                    .map(|cef| cef.manifest_path.clone())
            })
            .unwrap_or_else(|| "cef/manifest.toml".into());
        let table: toml::Table = BoundedFile::read_following_symlinks_to_string(
            self.0.checkout.root.join(manifest_path),
            MAX_MANIFEST_BYTES,
        )?
        .parse()?;
        match table.get(key) {
            Some(toml::Value::String(value)) => Ok(value.clone()),
            Some(toml::Value::Integer(value)) => Ok(value.to_string()),
            _ => Err(format!("Missing CEF manifest value: {key}").into()),
        }
    }

    pub(crate) fn framework(&self) -> Result<PathBuf> {
        Ok(PathBuf::from(
            self.0.get(
                "CEF_FRAMEWORK_DIR",
                self.0
                    .home()?
                    .join(".local/share/Chromium Embedded Framework.framework"),
            ),
        ))
    }

    pub(crate) fn validate(&self, framework: &Path) -> Result<()> {
        let binary = framework.join("Chromium Embedded Framework");
        if !crate::platform::ExecutableFile::from(&ReadMetadata::try_from(binary.clone())?.0).0 {
            return Err("CEF framework binary is not executable".into());
        }
        let version = self.value("cef_version")?;
        let numbers = version
            .split('.')
            .map(str::parse::<u64>)
            .collect::<result::Result<Vec<_>, _>>()?;
        if numbers.len() != 3 {
            return Err("Invalid CEF version".into());
        }
        let expected = format!("{}.0.{}", numbers[0] * 10 + numbers[1], numbers[2]);
        let command = NativeCommand(self.0.clone());
        let architectures = command.text("lipo", &[OsStr::new("-archs"), binary.as_os_str()])?;
        if !architectures.split_whitespace().any(|arch| arch == "arm64") {
            return Err("CEF framework is not ARM64".into());
        }
        let libraries = command.text("otool", &[OsStr::new("-L"), binary.as_os_str()])?;
        let actual = libraries
            .split("compatibility version ")
            .nth(1)
            .and_then(|value| value.split(',').next());
        if actual != Some(expected.as_str()) {
            return Err(format!("CEF version mismatch: expected {expected}").into());
        }
        let exports = command.text("nm", &[OsStr::new("-gU"), binary.as_os_str()])?;
        if !exports
            .lines()
            .any(|line| line.split_whitespace().last() == Some("_cef_set_os_crypt_keys"))
        {
            return Err("CEF does not export cef_set_os_crypt_keys".into());
        }
        Ok(())
    }
}

pub(crate) struct CefInstaller(pub(crate) Native);

impl CefInstaller {
    pub(crate) fn install(&self) -> Result<()> {
        let destination = CefManifest(self.0.clone()).framework()?;
        if Host::IS_MACOS {
            MacosCefInstaller::try_from((&self.0, destination.as_path()))?;
        } else {
            ExportCefInstaller::try_from((&self.0, destination.as_path()))?;
        }
        Ok(())
    }
}

struct MacosCefInstaller(());

impl TryFrom<(&Native, &Path)> for MacosCefInstaller {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, destination): (&Native, &Path)) -> Result<Self> {
        if !Host::IS_MACOS_ARM64 {
            return Err("Custom CEF is published only for macOS ARM64".into());
        }
        let manifest = CefManifest(native.clone());
        if manifest.validate(destination).is_ok() {
            return Ok(Self(()));
        }
        let parent = destination
            .parent()
            .ok_or("Missing CEF destination parent")?;
        CreateDirAll::try_from(parent.to_path_buf())?;
        let _lock = TargetLock::acquire(&native.checkout.root, parent)?;
        if manifest.validate(destination).is_ok() {
            return Ok(Self(()));
        }
        let expected = manifest.value("artifact_sha256")?;
        if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("CEF archive requires a pinned SHA-256 checksum".into());
        }
        let temporary = Temporary::create(parent, ".vmux-cef")?;
        let name = manifest.value("artifact_name")?;
        let archive = temporary.path().join(&name);
        let command = NativeCommand(native.clone());
        if let Some(source) = native.env_get("VMUX_CEF_ARCHIVE") {
            command.copy(Path::new(&source), &archive)?;
        } else {
            let default = format!(
                "https://github.com/{}/releases/download/{}/{}",
                manifest.value("artifact_repository")?,
                manifest.value("artifact_tag")?,
                name
            );
            ToolProbe(native.clone()).download(
                native
                    .get("VMUX_CEF_URL", default)
                    .to_str()
                    .ok_or("Invalid CEF URL")?,
                &archive,
            )?;
        }
        if command.checksum(&archive)? != expected {
            return Err("CEF archive checksum mismatch".into());
        }
        let extracted = temporary.path().join("extracted");
        CreateDir::try_from(extracted.clone())?;
        command.run(
            "tar",
            &[
                OsStr::new("-xzf"),
                archive.as_os_str(),
                OsStr::new("-C"),
                extracted.as_os_str(),
            ],
        )?;
        let framework = extracted.join("Chromium Embedded Framework.framework");
        manifest.validate(&framework)?;
        FrameworkSwap::try_from((framework.as_path(), destination))?;
        Ok(Self(()))
    }
}

struct ExportCefInstaller(());

impl TryFrom<(&Native, &Path)> for ExportCefInstaller {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, destination): (&Native, &Path)) -> Result<Self> {
        let lock: toml::Table = BoundedFile::read_following_symlinks_to_string(
            native.checkout.root.join("Cargo.lock"),
            MAX_MANIFEST_BYTES,
        )?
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
        let command = NativeCommand(native.clone());
        command.run(
            native.get("CARGO_BIN", "cargo"),
            &[
                OsStr::new("install"),
                OsStr::new(&format!("export-cef-dir@{version}")),
                OsStr::new("--force"),
            ],
        )?;
        let parent = destination
            .parent()
            .ok_or("Missing CEF destination parent")?;
        command.run(
            native.get("EXPORT_CEF_BIN", "export-cef-dir"),
            &[OsStr::new("--force"), parent.as_os_str()],
        )?;
        Ok(Self(()))
    }
}

pub(crate) struct CefHelper(pub(crate) Native);

impl CefHelper {
    pub(crate) fn install(&self) -> Result<()> {
        let config = DxProjectConfig::load(&self.0.checkout.root)?;
        let Some(cef) = config.packaging.and_then(|pkg| pkg.cef) else {
            return Ok(());
        };
        CargoEnvironment(self.0.clone()).configure()?;
        let installed = CefManifest(self.0.clone())
            .framework()?
            .join("Libraries")
            .join(&cef.helper_bin);
        let home = self.0.home()?;
        let xdg_cache = self.0.env_get("XDG_CACHE_HOME").map(PathBuf::from);
        let cache = PathBuf::from(self.0.get(
            "VMUX_CEF_HELPER_CACHE",
            crate::platform::CefHelperCacheDir::from((home.as_path(), xdg_cache.as_deref())).0,
        ));
        CreateDirAll::try_from(cache.clone())?;
        let _lock = TargetLock::acquire(&self.0.checkout.root, &cache)?;
        let fingerprint =
            HelperFingerprint::try_from((&self.0, cef.fingerprint_patches.as_slice()))?.0;
        let stamp = installed.with_file_name(format!(".vmux-{}.fingerprint", cef.helper_bin));
        if installed.is_file()
            && BoundedFile::read_following_symlinks_to_string(&stamp, 4096)
                .is_ok_and(|value| value.trim() == fingerprint)
        {
            return Ok(());
        }
        let command = NativeCommand(self.0.clone());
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
            NativeCargo(self.0.clone()).cargo(&args)?;
            let built = crate::repository::CheckoutDirectory::from((&self.0.checkout, "debug"))
                .0
                .join(&cef.helper_bin);
            if !crate::platform::ExecutableFile::from(&ReadMetadata::try_from(built.clone())?.0).0 {
                return Err("CEF helper build produced no executable".into());
            }
            let temporary = cached.with_extension("tmp");
            command.copy(&built, &temporary)?;
            Rename::try_from((temporary, cached.clone()))?;
        }
        let temporary = installed.with_extension("tmp");
        command.copy(&cached, &temporary)?;
        crate::platform::PermissionsModeSet::try_from((temporary.as_ref(), 0o755))
            .map(|value| value.0)?;
        Rename::try_from((temporary, installed.clone()))?;
        AtomicFile::write(&stamp, format!("{fingerprint}\n").as_bytes())?;
        Ok(())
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
        let command = NativeCommand(native.clone());
        let mut bytes = Vec::new();
        bytes.extend(
            command
                .text(native.get("RUSTC", "rustc"), &[OsStr::new("-vV")])?
                .bytes(),
        );
        for path in paths {
            bytes.extend(command.checksum(&path)?.bytes());
        }
        for key in [
            "RUSTFLAGS",
            "CARGO_ENCODED_RUSTFLAGS",
            "CARGO_BUILD_TARGET",
            "MACOSX_DEPLOYMENT_TARGET",
            "VMUX_CEF_SDK_CACHE",
            "RUSTC_WRAPPER",
        ] {
            bytes.extend(native.get(key, "").as_encoded_bytes());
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
        let backup_root = Temporary::create(parent, ".vmux-cef-backup")?;
        let backup = backup_root.path().join("previous");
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

        let staging = Temporary::create(directory.path(), ".vmux-cef").unwrap();
        let staged = staging.path().join("Chromium Embedded Framework.framework");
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
