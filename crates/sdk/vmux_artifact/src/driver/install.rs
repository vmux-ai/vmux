#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use vmux_job::{BlockingCancellation, Job};

use crate::driver::archive::ArchiveKind;
use crate::driver::download::{self, RemoteArtifact};
use crate::driver::store::{PackageStore, Receipt, ReceiptIo};
use crate::driver::temporary::TemporaryDirectory;
use crate::package_path::{PackageName, PackagePath};

#[derive(Clone)]
pub struct Prepare {
    pub staging: TemporaryDirectory,
}

impl Job for Prepare {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        if BlockingCancellation::canceled() {
            return Err("package preparation canceled".into());
        }
        std::fs::create_dir_all(self.staging.path.join("package"))
            .map_err(|error| error.to_string())
    }
}

#[derive(Clone)]
pub struct Download {
    pub artifact: RemoteArtifact,
    pub staging: TemporaryDirectory,
    pub relative: PathBuf,
    pub progress: crossbeam_channel::Sender<Transferred>,
    pub wake: Option<std::task::Waker>,
}

pub struct Transferred {
    pub bytes: u64,
    pub total: Option<u64>,
}

impl Job for Download {
    type Output = Result<(), String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Process
    }

    fn run(self) -> Self::Output {
        let mut updated: Option<std::time::Instant> = None;
        self.artifact.download_to(
            &self.staging.path.join(self.relative),
            download::PACKAGE_MAX_BYTES,
            |bytes, total| {
                if updated.is_none_or(|at| at.elapsed() >= std::time::Duration::from_millis(150))
                    || total == Some(bytes)
                {
                    let _ = self.progress.try_send(Transferred { bytes, total });
                    if let Some(wake) = &self.wake {
                        wake.wake_by_ref();
                    }
                    updated = Some(std::time::Instant::now());
                }
            },
        )
    }
}

#[derive(Clone)]
pub struct Extract {
    pub staging: TemporaryDirectory,
    pub relative: PathBuf,
    pub kind: ArchiveKind,
    pub single_name: String,
}

impl Job for Extract {
    type Output = Result<(), String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Process
    }

    fn run(self) -> Self::Output {
        if BlockingCancellation::canceled() {
            return Err("package archive extraction canceled".into());
        }
        self.kind.extract(
            &self.staging.path.join(self.relative),
            &self.staging.path.join("package"),
            &self.single_name,
        )
    }
}

#[derive(Clone)]
pub struct MakeExecutable {
    pub staging: TemporaryDirectory,
    pub relative: PathBuf,
}

impl Job for MakeExecutable {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        if BlockingCancellation::canceled() {
            return Err("package executable preparation canceled".into());
        }
        let package_root = self.staging.path.join("package");
        let scoped = vmux_path::ScopedPath::resolve(&package_root, &self.relative)
            .map_err(|_| "package executable escapes staging".to_string())?;
        let path = scoped
            .as_path()
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let canonical_root = package_root
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if !path.starts_with(canonical_root) {
            return Err("package executable escapes staging".into());
        }
        let metadata = std::fs::metadata(&path).map_err(|error| error.to_string())?;
        if !metadata.is_file() {
            return Err(format!(
                "package executable is not a regular file: {}",
                path.display()
            ));
        }
        #[cfg(unix)]
        {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(path, permissions).map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct WriteReceipt {
    pub directory: PathBuf,
    pub receipt: Receipt,
    pub staging: Option<TemporaryDirectory>,
}

impl Job for WriteReceipt {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        if BlockingCancellation::canceled() {
            return Err("package receipt write canceled".into());
        }
        let _staging = self.staging;
        std::fs::create_dir_all(&self.directory).map_err(|error| error.to_string())?;
        ReceiptIo::write(&self.receipt, &self.directory).map_err(|error| error.to_string())
    }
}

#[derive(Clone)]
pub struct Link {
    pub store: PackageStore,
    pub package: PackageName,
    pub file: PackagePath,
    pub name: PackageName,
}

impl Job for Link {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        if BlockingCancellation::canceled() {
            return Err("package bin linking canceled".into());
        }
        self.store
            .link_bin(&self.package, &self.file, &self.name)
            .map_err(|error| error.to_string())
    }
}

#[derive(Clone)]
pub struct Remove {
    pub store: PackageStore,
    pub name: PackageName,
}

impl Job for Remove {
    type Output = Result<(), String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }

    fn run(self) -> Self::Output {
        if BlockingCancellation::canceled() {
            return Err("package removal canceled".into());
        }
        self.store
            .remove_package_dir(&self.name)
            .map_err(|error| error.to_string())
    }
}

#[derive(Clone)]
pub struct Unlink {
    pub path: PathBuf,
    pub expected: PathBuf,
}

impl Unlink {
    fn target(path: &Path) -> PathBuf {
        let Some(parent) = path.parent() else {
            return path.to_path_buf();
        };
        let parent = vmux_path::PathIdentity::resolve(parent)
            .as_path()
            .to_path_buf();
        match path.file_name() {
            Some(name) => parent.join(name),
            None => parent,
        }
    }
}

impl Job for Unlink {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        if BlockingCancellation::canceled() {
            return Err("package bin unlink canceled".into());
        }
        let metadata = match self.path.symlink_metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.to_string()),
        };
        if metadata.file_type().is_symlink() {
            let target = std::fs::read_link(&self.path).map_err(|error| error.to_string())?;
            let target = if target.is_absolute() {
                target
            } else {
                self.path.parent().unwrap_or(Path::new("/")).join(target)
            };
            if Self::target(&target) != Self::target(&self.expected) {
                return Ok(());
            }
        } else {
            #[cfg(not(unix))]
            if metadata.file_type().is_file() {
                let same = std::fs::metadata(&self.expected)
                    .ok()
                    .filter(|exp| exp.is_file() && exp.len() == metadata.len())
                    .and_then(|_| {
                        let mut a = std::fs::OpenOptions::new()
                            .read(true)
                            .open(&self.path)
                            .ok()?;
                        let mut b = std::fs::OpenOptions::new()
                            .read(true)
                            .open(&self.expected)
                            .ok()?;
                        let (mut buf_a, mut buf_b) = ([0u8; 8192], [0u8; 8192]);
                        loop {
                            let n = std::io::Read::read(&mut a, &mut buf_a).ok()?;
                            let m = std::io::Read::read(&mut b, &mut buf_b).ok()?;
                            if n != m || buf_a[..n] != buf_b[..m] {
                                return Some(false);
                            }
                            if n == 0 {
                                return Some(true);
                            }
                        }
                    })
                    .unwrap_or(false);
                if !same {
                    return Ok(());
                }
            } else {
                return Ok(());
            }
            #[cfg(unix)]
            return Ok(());
        }
        match std::fs::remove_file(self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}
