use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{self, Read};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use vmux_path::Executable;

use crate::package_path::{PackageName, PackagePath};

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
    const RECEIPT_MAX_BYTES: u64 = 1024 * 1024;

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
        self.registries_dir().join("registry.json")
    }

    pub fn package_dir(&self, name: &PackageName) -> PathBuf {
        self.packages_dir().join(name.as_str())
    }

    pub fn write_receipt(&self, name: &PackageName, receipt: &Receipt) -> io::Result<()> {
        let directory = self.package_dir(name);
        std::fs::create_dir_all(&directory)?;
        ReceiptIo::write(receipt, &directory)
    }

    pub fn read_receipt(&self, name: &PackageName) -> Option<Receipt> {
        let path = self.receipt_path(name);
        let pre_meta = std::fs::symlink_metadata(&path).ok()?;
        if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
            return None;
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(&path).ok()?;
        if !file.metadata().ok()?.file_type().is_file() {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(Self::RECEIPT_MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > Self::RECEIPT_MAX_BYTES {
            return None;
        }
        let receipt: Receipt = serde_json::from_slice(&bytes).ok()?;
        (receipt.name == *name).then_some(receipt)
    }

    pub fn is_installed(&self, name: &PackageName) -> bool {
        std::fs::symlink_metadata(self.receipt_path(name))
            .is_ok_and(|meta| meta.file_type().is_file())
    }

    pub fn link_bin(
        &self,
        name: &PackageName,
        file: &PackagePath,
        link_name: &PackageName,
    ) -> io::Result<()> {
        let bin = self.bin_dir();
        std::fs::create_dir_all(&bin)?;
        let link = bin.join(link_name.as_str());
        let target = self.package_dir(name).join(file.as_path());
        if !target.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("package binary does not exist: {}", target.display()),
            ));
        }
        let seq = LINK_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let temporary = bin.join(format!(
            ".{}.{}.{}.tmp",
            link_name.as_str(),
            std::process::id(),
            seq
        ));
        let _ = std::fs::remove_file(&temporary);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&target, &temporary)?;
        }
        #[cfg(not(unix))]
        {
            std::fs::copy(&target, &temporary)?;
        }
        if let Err(error) = std::fs::rename(&temporary, link) {
            let _ = std::fs::remove_file(&temporary);
            return Err(error);
        }
        Ok(())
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
        let mut parts = vec![self.bin_dir()];
        if let Some(path) = std::env::var_os("PATH") {
            parts.extend(std::env::split_paths(&path));
        }
        std::env::join_paths(parts).unwrap_or_default()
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

    fn receipt_path(&self, name: &PackageName) -> PathBuf {
        self.package_dir(name).join("vmux-receipt.json")
    }
}

pub struct ReceiptIo;

impl ReceiptIo {
    pub fn write(receipt: &Receipt, package_dir: &Path) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(receipt)?;
        vmux_path::AtomicFile::write(package_dir.join("vmux-receipt.json"), &json)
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
        let tmp = tempfile::tempdir().unwrap();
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
        let tmp = tempfile::tempdir().unwrap();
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
        let tmp = tempfile::tempdir().unwrap();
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
        let tmp = tempfile::tempdir().unwrap();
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
        let tmp = tempfile::tempdir().unwrap();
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
        let tmp = tempfile::tempdir().unwrap();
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
        let tmp = tempfile::tempdir().unwrap();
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
