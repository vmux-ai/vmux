use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{self, Component, Path, PathBuf};
use std::process;

use serde::{Deserialize, Serialize};
use vmux_path::{
    AtomicEncoded, BoundedRegular, Executable, FileCodecError, SystemPathEnv, TempSequence,
};

use crate::installer::package_path::{PackageName, PackagePath};
use crate::platform::installer::{BinLinkStaged, RegularNonReparse, StagedBinReplaced};

const REGISTRY_FILE: &str = "registry.json";
const MAX_RECEIPT_BYTES: u64 = 1024 * 1024;
pub const RECEIPT_FILE: &str = "vmux-receipt.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageStore {
    pub root: PathBuf,
}

impl From<PathBuf> for PackageStore {
    fn from(root: PathBuf) -> Self {
        Self { root }
    }
}

impl From<&Path> for PackageStore {
    fn from(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }
}

impl From<&PathBuf> for PackageStore {
    fn from(root: &PathBuf) -> Self {
        Self { root: root.clone() }
    }
}

impl AsRef<Path> for PackageStore {
    fn as_ref(&self) -> &Path {
        &self.root
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageLayout {
    pub bin_dir: PathBuf,
    pub packages_dir: PathBuf,
    pub staging_dir: PathBuf,
    pub registries_dir: PathBuf,
    pub catalog_path: PathBuf,
}

impl From<&PackageStore> for PackageLayout {
    fn from(store: &PackageStore) -> Self {
        let registries_dir = store.root.join("registries");
        Self {
            bin_dir: store.root.join("bin"),
            packages_dir: store.root.join("packages"),
            staging_dir: store.root.join("staging"),
            catalog_path: registries_dir.join(REGISTRY_FILE),
            registries_dir,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageDir(pub PathBuf);

impl From<(&PackageStore, &PackageName)> for PackageDir {
    fn from((store, name): (&PackageStore, &PackageName)) -> Self {
        Self(store.root.join("packages").join(name.as_ref()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiptPath(pub PathBuf);

impl From<(&PackageStore, &PackageName)> for ReceiptPath {
    fn from((store, name): (&PackageStore, &PackageName)) -> Self {
        Self(PackageDir::from((store, name)).0.join(RECEIPT_FILE))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "installer-jobs", derive(bevy_ecs::prelude::Component))]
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

impl From<(&PackageStore, &str)> for Resolution {
    fn from((store, command): (&PackageStore, &str)) -> Self {
        let mut components = Path::new(command).components();
        let is_bare_name = !command.contains(path::is_separator)
            && matches!(
                (components.next(), components.next()),
                (Some(Component::Normal(_)), None)
            );
        if is_bare_name {
            let managed = PackageLayout::from(store).bin_dir.join(command);
            if managed.is_file() {
                return Self::Managed(managed);
            }
        }
        if Executable::try_from(command).ok().is_some() {
            return Self::OnPath;
        }
        Self::Missing
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiptWritten(pub ());

impl TryFrom<(&Path, &Receipt)> for ReceiptWritten {
    type Error = io::Error;

    fn try_from((package_dir, receipt): (&Path, &Receipt)) -> io::Result<Self> {
        let path = package_dir.join(RECEIPT_FILE);
        AtomicEncoded::try_from((path.as_ref(), receipt, serde_json::to_vec_pretty))
            .map(|_| ())
            .map_err(|error| match error {
                FileCodecError::Io(error) => error,
                FileCodecError::Encode(error) | FileCodecError::Decode(error) => {
                    io::Error::other(error)
                }
            })?;
        Ok(Self(()))
    }
}

impl TryFrom<(&PackageStore, &PackageName, &Receipt)> for ReceiptWritten {
    type Error = io::Error;

    fn try_from(
        (store, name, receipt): (&PackageStore, &PackageName, &Receipt),
    ) -> io::Result<Self> {
        let directory = PackageDir::from((store, name)).0;
        fs::create_dir_all(&directory)?;
        Self::try_from((directory.as_path(), receipt))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredReceipt(pub Option<Receipt>);

impl From<(&PackageStore, &PackageName)> for StoredReceipt {
    fn from((store, name): (&PackageStore, &PackageName)) -> Self {
        let path = ReceiptPath::from((store, name)).0;
        let receipt = fs::symlink_metadata(&path)
            .ok()
            .filter(|meta| RegularNonReparse::from(meta).0)
            .and_then(|_| {
                Vec::<u8>::try_from(BoundedRegular(path.as_ref(), MAX_RECEIPT_BYTES))
                    .map_err(FileCodecError::Io)
                    .and_then(|bytes| {
                        let bytes: &[u8] = &bytes;
                        ({ serde_json::from_slice::<Receipt>(bytes) })
                            .map_err(FileCodecError::Decode)
                    })
                    .ok()
            })
            .filter(|receipt| receipt.name == *name);
        Self(receipt)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageInstalled(pub bool);

impl From<(&PackageStore, &PackageName)> for PackageInstalled {
    fn from((store, name): (&PackageStore, &PackageName)) -> Self {
        let path = ReceiptPath::from((store, name)).0;
        Self(fs::symlink_metadata(path).is_ok_and(|meta| RegularNonReparse::from(&meta).0))
    }
}

#[derive(Clone, Copy)]
pub struct BinLinkRequest<'a> {
    pub store: &'a PackageStore,
    pub package: &'a PackageName,
    pub file: &'a PackagePath,
    pub link_name: &'a PackageName,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BinLinked(pub ());

impl TryFrom<BinLinkRequest<'_>> for BinLinked {
    type Error = io::Error;

    fn try_from(request: BinLinkRequest<'_>) -> io::Result<Self> {
        let bin = PackageLayout::from(request.store).bin_dir;
        let file_path: &Path = request.file.as_ref();
        let target = PackageDir::from((request.store, request.package))
            .0
            .join(file_path);
        fs::create_dir_all(&bin)?;
        let link = bin.join(request.link_name.as_ref());
        if !target.is_file() {
            return Err(io::Error::new(
                ErrorKind::NotFound,
                format!("package binary does not exist: {}", target.display()),
            ));
        }
        let seq = TempSequence::from(()).0;
        let temporary = bin.join(format!(
            ".{}.{}.{}.tmp",
            request.link_name.as_ref(),
            process::id(),
            seq
        ));
        let _ = fs::remove_file(&temporary);
        let _ = BinLinkStaged::try_from((target.as_path(), temporary.as_path()))?;
        if let Err(error) = StagedBinReplaced::try_from((temporary.as_path(), link.as_path())) {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        Ok(Self(()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagedBinPath(pub Option<PathBuf>);

impl From<(&PackageStore, &PackageName)> for ManagedBinPath {
    fn from((store, name): (&PackageStore, &PackageName)) -> Self {
        let path = StoredReceipt::from((store, name)).0.and_then(|receipt| {
            let link_name = receipt.bin.keys().next()?;
            let candidate = PackageLayout::from(store).bin_dir.join(link_name.as_ref());
            candidate.exists().then_some(candidate)
        });
        Self(path)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageRemoved(pub ());

impl TryFrom<(&PackageStore, &PackageName)> for PackageRemoved {
    type Error = io::Error;

    fn try_from((store, name): (&PackageStore, &PackageName)) -> io::Result<Self> {
        let directory = PackageDir::from((store, name)).0;
        if directory.exists() {
            fs::remove_dir_all(directory)?;
        }
        Ok(Self(()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerPathEnv(pub OsString);

impl From<&PackageStore> for ServerPathEnv {
    fn from(store: &PackageStore) -> Self {
        let mut parts = vec![PackageLayout::from(store).bin_dir];
        if let Some(path) = Option::<OsString>::from(SystemPathEnv) {
            parts.extend(env::split_paths(&path));
        }
        Self(env::join_paths(parts).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    #[cfg(unix)]
    use std::os::unix::fs as unix_fs;

    use vmux_test::TempDir;

    use super::*;

    fn sample_receipt(name: &str) -> Receipt {
        let mut bin = BTreeMap::new();
        bin.insert(
            PackageName::try_from(name).unwrap(),
            PackagePath::try_from(format!("{name}-bin").as_str()).unwrap(),
        );
        Receipt {
            name: PackageName::try_from(name).unwrap(),
            version: Some("1.0".into()),
            source_id: "pkg:github/x/y@1.0".into(),
            bin,
        }
    }

    #[test]
    fn write_read_installed_roundtrip() {
        let tmp = TempDir::new("vmux-os-store").unwrap();
        let store = PackageStore::from(tmp.path());
        let name = PackageName::try_from("foo").unwrap();
        let pkgdir = PackageDir::from((&store, &name)).0;
        fs::create_dir_all(&pkgdir).unwrap();
        fs::write(pkgdir.join("foo-bin"), b"#!/bin/sh\n").unwrap();
        ReceiptWritten::try_from((&store, &name, &sample_receipt("foo"))).unwrap();

        assert!(PackageInstalled::from((&store, &name)).0);
        assert_eq!(
            StoredReceipt::from((&store, &name))
                .0
                .unwrap()
                .version
                .as_deref(),
            Some("1.0")
        );
    }

    #[test]
    fn removing_a_package_directory_preserves_the_bin_namespace() {
        let tmp = TempDir::new("vmux-os-store").unwrap();
        let store = PackageStore::from(tmp.path());
        let name = PackageName::try_from("foo").unwrap();
        let bin_name = PackageName::try_from("foo").unwrap();
        let package_binary = PackagePath::try_from("foo-bin").unwrap();
        let pkgdir = PackageDir::from((&store, &name)).0;
        fs::create_dir_all(&pkgdir).unwrap();
        fs::write(pkgdir.join("foo-bin"), b"x").unwrap();
        ReceiptWritten::try_from((&store, &name, &sample_receipt("foo"))).unwrap();
        BinLinked::try_from(BinLinkRequest {
            store: &store,
            package: &name,
            file: &package_binary,
            link_name: &bin_name,
        })
        .unwrap();

        assert!(ManagedBinPath::from((&store, &name)).0.is_some());
        PackageRemoved::try_from((&store, &name)).unwrap();
        assert!(!PackageInstalled::from((&store, &name)).0);
        let bin_entry = PackageLayout::from(&store).bin_dir.join("foo");
        #[cfg(unix)]
        assert!(bin_entry.is_symlink());
        #[cfg(not(unix))]
        assert!(bin_entry.exists());
    }

    #[test]
    fn resolution_prefers_managed_then_path_then_missing() {
        let tmp = TempDir::new("vmux-os-store").unwrap();
        let store = PackageStore::from(tmp.path());
        let name = PackageName::try_from("foo").unwrap();
        let bin_name = PackageName::try_from("foo").unwrap();
        let package_binary = PackagePath::try_from("foo-bin").unwrap();
        let pkgdir = PackageDir::from((&store, &name)).0;
        fs::create_dir_all(&pkgdir).unwrap();
        fs::write(pkgdir.join("foo-bin"), b"x").unwrap();
        ReceiptWritten::try_from((&store, &name, &sample_receipt("foo"))).unwrap();
        BinLinked::try_from(BinLinkRequest {
            store: &store,
            package: &name,
            file: &package_binary,
            link_name: &bin_name,
        })
        .unwrap();
        assert!(matches!(
            Resolution::from((&store, "foo")),
            Resolution::Managed(_)
        ));
        assert_eq!(Resolution::from((&store, "cargo")), Resolution::OnPath);
        assert_eq!(
            Resolution::from((&store, "definitely-not-real-zzz")),
            Resolution::Missing
        );
    }

    #[test]
    fn invalid_or_mismatched_receipts_are_ignored() {
        let tmp = TempDir::new("vmux-os-store").unwrap();
        let store = PackageStore::from(tmp.path());
        let name = PackageName::try_from("foo").unwrap();
        let dir = PackageDir::from((&store, &name)).0;
        fs::create_dir_all(&dir).unwrap();

        fs::write(
            dir.join("vmux-receipt.json"),
            r#"{"name":"foo","version":null,"source_id":"x","bin":{"../../escape":"bin"}}"#,
        )
        .unwrap();
        assert!(StoredReceipt::from((&store, &name)).0.is_none());

        fs::write(
            dir.join("vmux-receipt.json"),
            r#"{"name":"bar","version":null,"source_id":"x","bin":{}}"#,
        )
        .unwrap();
        assert!(StoredReceipt::from((&store, &name)).0.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_in_bin_dir_is_not_managed() {
        let tmp = TempDir::new("vmux-os-store").unwrap();
        let store = PackageStore::from(tmp.path());
        let bin_dir = PackageLayout::from(&store).bin_dir;
        fs::create_dir_all(&bin_dir).unwrap();
        unix_fs::symlink(
            tmp.path().join("missing-target"),
            bin_dir.join("dangling-tool-zzz"),
        )
        .unwrap();

        assert_eq!(
            Resolution::from((&store, "dangling-tool-zzz")),
            Resolution::Missing
        );
    }

    #[test]
    fn absolute_and_relative_paths_are_not_resolved_as_managed() {
        let tmp = TempDir::new("vmux-os-store").unwrap();
        let store = PackageStore::from(tmp.path());
        let plain_file = tmp.path().join("plain-file");
        fs::write(&plain_file, b"not-executable").unwrap();
        assert!(!matches!(
            Resolution::from((&store, plain_file.to_str().unwrap())),
            Resolution::Managed(_)
        ));
        assert!(!matches!(
            Resolution::from((&store, "../plain-file")),
            Resolution::Managed(_)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn read_receipt_and_is_installed_reject_symlinks_and_fifos() {
        let tmp = TempDir::new("vmux-os-store").unwrap();
        let store = PackageStore::from(tmp.path());
        let name = PackageName::try_from("demo").unwrap();
        let pkg_dir = PackageDir::from((&store, &name)).0;
        fs::create_dir_all(&pkg_dir).unwrap();

        let outside = tmp.path().join("outside-receipt.json");
        let receipt = Receipt {
            name: name.clone(),
            version: Some("1.0.0".into()),
            source_id: "test".into(),
            bin: BTreeMap::new(),
        };
        fs::write(&outside, serde_json::to_vec(&receipt).unwrap()).unwrap();
        let link = pkg_dir.join("vmux-receipt.json");
        unix_fs::symlink(&outside, &link).unwrap();
        assert!(!PackageInstalled::from((&store, &name)).0);
        assert!(StoredReceipt::from((&store, &name)).0.is_none());

        fs::remove_file(&link).unwrap();
        let cname = CString::new(link.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
        assert!(!PackageInstalled::from((&store, &name)).0);
        assert!(StoredReceipt::from((&store, &name)).0.is_none());
    }
}
