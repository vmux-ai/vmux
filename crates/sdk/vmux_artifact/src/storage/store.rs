use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use vmux_path::{AtomicFile, BoundedFile, Executable, FileCodecError};

use crate::package_path::{PackageName, PackagePath};
use crate::platform::{ArtifactPlatform, Host};

const REGISTRY_FILE: &str = "registry.json";
pub const RECEIPT_FILE: &str = "vmux-receipt.json";

static LINK_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageStore {
    root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jobs", derive(bevy_ecs::prelude::Component))]
pub struct Receipt {
    pub name: PackageName,
    pub version: Option<String>,
    pub source_id: String,
    pub bin: BTreeMap<PackageName, PackagePath>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    Managed(PathBuf),
    OnPath,
    Missing,
}

impl PackageStore {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn path(&self) -> &Path {
        &self.root
    }

    pub fn bin_dir(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn packages_dir(&self) -> PathBuf {
        self.root.join("packages")
    }

    pub fn staging_dir(&self) -> PathBuf {
        self.root.join("staging")
    }

    pub fn registries_dir(&self) -> PathBuf {
        self.root.join("registries")
    }

    pub fn catalog_path(&self) -> PathBuf {
        self.registries_dir().join(REGISTRY_FILE)
    }

    pub fn package_dir(&self, name: &PackageName) -> PathBuf {
        self.packages_dir().join(name.as_str())
    }

    pub fn write_receipt(&self, name: &PackageName, receipt: &Receipt) -> io::Result<()> {
        let directory = self.package_dir(name);
        std::fs::create_dir_all(&directory)?;
        ReceiptFile::in_dir(&directory).write(receipt)
    }

    pub fn read_receipt(&self, name: &PackageName) -> Option<Receipt> {
        ReceiptFile(self.receipt_path(name)).read(name)
    }

    pub fn is_installed(&self, name: &PackageName) -> bool {
        std::fs::symlink_metadata(self.receipt_path(name))
            .is_ok_and(|meta| Host::is_regular_non_reparse(&meta))
    }

    pub fn link_bin(
        &self,
        name: &PackageName,
        file: &PackagePath,
        link_name: &PackageName,
    ) -> io::Result<()> {
        BinLinker {
            bin: &self.bin_dir(),
            target: &self.package_dir(name).join(file.as_path()),
        }
        .link(link_name)
    }

    pub fn bin_path(&self, name: &PackageName) -> Option<PathBuf> {
        let receipt = self.read_receipt(name)?;
        let link_name = receipt.bin.keys().next()?;
        let path = self.bin_dir().join(link_name.as_str());
        path.exists().then_some(path)
    }

    pub fn remove_package_dir(&self, name: &PackageName) -> io::Result<()> {
        let directory = self.package_dir(name);
        if directory.exists() {
            std::fs::remove_dir_all(directory)?;
        }
        Ok(())
    }

    pub fn server_path_env(&self) -> std::ffi::OsString {
        Executable::prepend_path_env(self.bin_dir())
    }

    pub fn resolve_command(&self, command: &str) -> Resolution {
        let mut components = Path::new(command).components();
        let is_bare_name = !command.contains(std::path::is_separator)
            && matches!(
                (components.next(), components.next()),
                (Some(std::path::Component::Normal(_)), None)
            );
        if is_bare_name {
            let managed = self.bin_dir().join(command);
            if managed.is_file() {
                return Resolution::Managed(managed);
            }
        }
        if Executable::find(command).is_some() {
            return Resolution::OnPath;
        }
        Resolution::Missing
    }

    pub fn receipt_path(&self, name: &PackageName) -> PathBuf {
        self.package_dir(name).join(RECEIPT_FILE)
    }
}

struct BinLinker<'a> {
    bin: &'a Path,
    target: &'a Path,
}

impl BinLinker<'_> {
    fn link(&self, link_name: &PackageName) -> io::Result<()> {
        std::fs::create_dir_all(self.bin)?;
        let link = self.bin.join(link_name.as_str());
        if !self.target.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("package binary does not exist: {}", self.target.display()),
            ));
        }
        let seq = LINK_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let temporary = self.bin.join(format!(
            ".{}.{}.{}.tmp",
            link_name.as_str(),
            std::process::id(),
            seq
        ));
        let _ = std::fs::remove_file(&temporary);
        Host::stage_bin_link(self.target, &temporary)?;
        if let Err(error) = Host::replace_staged_bin(&temporary, &link) {
            let _ = std::fs::remove_file(&temporary);
            return Err(error);
        }
        Ok(())
    }
}

pub(crate) struct ReceiptFile(PathBuf);

impl ReceiptFile {
    const MAX_BYTES: u64 = 1024 * 1024;

    pub(crate) fn in_dir(package_dir: &Path) -> Self {
        Self(package_dir.join(RECEIPT_FILE))
    }

    pub(crate) fn write(&self, receipt: &Receipt) -> io::Result<()> {
        AtomicFile::write_encoded(&self.0, receipt, serde_json::to_vec_pretty).map_err(|error| {
            match error {
                FileCodecError::Io(error) => error,
                FileCodecError::Encode(error) | FileCodecError::Decode(error) => {
                    io::Error::other(error)
                }
            }
        })
    }

    pub(crate) fn read(&self, name: &PackageName) -> Option<Receipt> {
        Host::is_regular_non_reparse(&std::fs::symlink_metadata(&self.0).ok()?).then_some(())?;
        BoundedFile::read_decoded(&self.0, Self::MAX_BYTES, |bytes| {
            serde_json::from_slice::<Receipt>(bytes)
        })
        .ok()
        .filter(|receipt| receipt.name == *name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Receipt {
        fn sample(name: &str) -> Self {
            let mut bin = BTreeMap::new();
            bin.insert(
                PackageName::parse(name).unwrap(),
                PackagePath::parse(&format!("{name}-bin")).unwrap(),
            );
            Self {
                name: PackageName::parse(name).unwrap(),
                version: Some("1.0".into()),
                source_id: "pkg:github/x/y@1.0".into(),
                bin,
            }
        }
    }

    #[test]
    fn write_read_installed_roundtrip() {
        let tmp = vmux_test::TestTempDir::new("vmux-artifact-store").unwrap();
        let store = PackageStore::at(tmp.path());
        let name = PackageName::parse("foo").unwrap();
        let pkgdir = store.package_dir(&name);
        std::fs::create_dir_all(&pkgdir).unwrap();
        std::fs::write(pkgdir.join("foo-bin"), b"#!/bin/sh\n").unwrap();
        store.write_receipt(&name, &Receipt::sample("foo")).unwrap();

        assert!(store.is_installed(&name));
        assert_eq!(
            store.read_receipt(&name).unwrap().version.as_deref(),
            Some("1.0")
        );
    }

    #[test]
    fn removing_a_package_directory_preserves_the_bin_namespace() {
        let tmp = vmux_test::TestTempDir::new("vmux-artifact-store").unwrap();
        let store = PackageStore::at(tmp.path());
        let name = PackageName::parse("foo").unwrap();
        let bin_name = PackageName::parse("foo").unwrap();
        let package_binary = PackagePath::parse("foo-bin").unwrap();
        let pkgdir = store.package_dir(&name);
        std::fs::create_dir_all(&pkgdir).unwrap();
        std::fs::write(pkgdir.join("foo-bin"), b"x").unwrap();
        store.write_receipt(&name, &Receipt::sample("foo")).unwrap();
        store.link_bin(&name, &package_binary, &bin_name).unwrap();

        assert!(store.bin_path(&name).is_some());
        store.remove_package_dir(&name).unwrap();
        assert!(!store.is_installed(&name));
        assert!(store.bin_dir().join("foo").is_symlink());
    }

    #[test]
    fn resolution_prefers_managed_then_path_then_missing() {
        let tmp = vmux_test::TestTempDir::new("vmux-artifact-store").unwrap();
        let store = PackageStore::at(tmp.path());
        let name = PackageName::parse("foo").unwrap();
        let bin_name = PackageName::parse("foo").unwrap();
        let package_binary = PackagePath::parse("foo-bin").unwrap();
        let pkgdir = store.package_dir(&name);
        std::fs::create_dir_all(&pkgdir).unwrap();
        std::fs::write(pkgdir.join("foo-bin"), b"x").unwrap();
        store.write_receipt(&name, &Receipt::sample("foo")).unwrap();
        store.link_bin(&name, &package_binary, &bin_name).unwrap();
        assert!(matches!(
            store.resolve_command("foo"),
            Resolution::Managed(_)
        ));
        assert_eq!(store.resolve_command("cargo"), Resolution::OnPath);
        assert_eq!(
            store.resolve_command("definitely-not-real-zzz"),
            Resolution::Missing
        );
    }

    #[test]
    fn invalid_or_mismatched_receipts_are_ignored() {
        let tmp = vmux_test::TestTempDir::new("vmux-artifact-store").unwrap();
        let store = PackageStore::at(tmp.path());
        let name = PackageName::parse("foo").unwrap();
        let dir = store.package_dir(&name);
        std::fs::create_dir_all(&dir).unwrap();

        std::fs::write(
            dir.join("vmux-receipt.json"),
            r#"{"name":"foo","version":null,"source_id":"x","bin":{"../../escape":"bin"}}"#,
        )
        .unwrap();
        assert!(store.read_receipt(&name).is_none());

        std::fs::write(
            dir.join("vmux-receipt.json"),
            r#"{"name":"bar","version":null,"source_id":"x","bin":{}}"#,
        )
        .unwrap();
        assert!(store.read_receipt(&name).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_in_bin_dir_is_not_managed() {
        let tmp = vmux_test::TestTempDir::new("vmux-artifact-store").unwrap();
        let store = PackageStore::at(tmp.path());
        std::fs::create_dir_all(store.bin_dir()).unwrap();
        std::os::unix::fs::symlink(
            tmp.path().join("missing-target"),
            store.bin_dir().join("dangling-tool-zzz"),
        )
        .unwrap();

        assert_eq!(
            store.resolve_command("dangling-tool-zzz"),
            Resolution::Missing
        );
    }

    #[test]
    fn absolute_and_relative_paths_are_not_resolved_as_managed() {
        let tmp = vmux_test::TestTempDir::new("vmux-artifact-store").unwrap();
        let store = PackageStore::at(tmp.path());
        let plain_file = tmp.path().join("plain-file");
        std::fs::write(&plain_file, b"not-executable").unwrap();
        assert!(!matches!(
            store.resolve_command(plain_file.to_str().unwrap()),
            Resolution::Managed(_)
        ));
        assert!(!matches!(
            store.resolve_command("../plain-file"),
            Resolution::Managed(_)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn read_receipt_and_is_installed_reject_symlinks_and_fifos() {
        let tmp = vmux_test::TestTempDir::new("vmux-artifact-store").unwrap();
        let store = PackageStore::at(tmp.path());
        let name = PackageName::parse("demo").unwrap();
        std::fs::create_dir_all(store.package_dir(&name)).unwrap();

        let outside = tmp.path().join("outside-receipt.json");
        let receipt = Receipt {
            name: name.clone(),
            version: Some("1.0.0".into()),
            source_id: "test".into(),
            bin: BTreeMap::new(),
        };
        std::fs::write(&outside, serde_json::to_vec(&receipt).unwrap()).unwrap();
        let link = store.package_dir(&name).join("vmux-receipt.json");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert!(!store.is_installed(&name));
        assert!(store.read_receipt(&name).is_none());

        std::fs::remove_file(&link).unwrap();
        let cname = std::ffi::CString::new(link.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
        assert!(!store.is_installed(&name));
        assert!(store.read_receipt(&name).is_none());
    }
}
