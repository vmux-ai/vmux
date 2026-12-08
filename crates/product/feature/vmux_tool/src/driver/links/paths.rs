use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Weak};

use vmux_job::BlockingCancellation;

use super::directory::{NativeDirectory, OwnedDirectory};
use super::{PathReceipt, PathReceiptOps};

pub(super) struct LinkPaths {
    pub(super) source: PathBuf,
    pub(super) target: PathBuf,
    boundary: Option<PathBuf>,
}

impl LinkPaths {
    pub(super) fn new(
        source: PathBuf,
        target: PathBuf,
        boundary: Option<PathBuf>,
    ) -> Result<Self, String> {
        if !source.is_absolute() || !target.is_absolute() {
            return Err("link paths must be absolute".into());
        }
        let source = if boundary.is_some() {
            Self::scoped_source(&source)?
        } else {
            vmux_path::PathIdentity::resolve(source).into_path_buf()
        };
        if let Some(root) = &boundary {
            let root = root.canonicalize().map_err(|error| error.to_string())?;
            if !source.starts_with(&root) {
                return Err("link source resolves outside the isolated data root".into());
            }
        }
        Ok(Self {
            source,
            target: vmux_path::PathIdentity::lexical(target).into_path_buf(),
            boundary,
        })
    }

    fn scoped_source(source: &Path) -> Result<PathBuf, String> {
        let mut candidate = source.to_path_buf();
        for _ in 0..128 {
            let mut replacement = None;
            for ancestor in candidate.ancestors() {
                let suffix = candidate
                    .strip_prefix(ancestor)
                    .map_err(|error| error.to_string())?;
                match ancestor.canonicalize() {
                    Ok(resolved) => {
                        return Ok(
                            vmux_path::PathIdentity::lexical(resolved.join(suffix)).into_path_buf()
                        );
                    }
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::NotFound | ErrorKind::NotADirectory
                        ) => {}
                    Err(error) => return Err(error.to_string()),
                }
                match std::fs::symlink_metadata(ancestor) {
                    Ok(metadata) if metadata.is_symlink() => {
                        let destination =
                            std::fs::read_link(ancestor).map_err(|error| error.to_string())?;
                        let parent = ancestor.parent().ok_or("link source has no parent")?;
                        replacement = Some(parent.join(destination).join(suffix));
                        break;
                    }
                    Ok(_) => return Err("link source ancestor could not be resolved".into()),
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::NotFound | ErrorKind::NotADirectory
                        ) => {}
                    Err(error) => return Err(error.to_string()),
                }
            }
            let Some(replacement) = replacement else {
                return Err("link source has no resolvable ancestor".into());
            };
            candidate = replacement;
        }
        Err("link source symlink expansion exceeds 128".into())
    }

    pub(super) fn name(&self) -> Result<std::ffi::OsString, String> {
        self.target
            .file_name()
            .map(std::ffi::OsStr::to_os_string)
            .ok_or_else(|| "link target has no filename".into())
    }

    pub(super) fn parent(
        &self,
        create: bool,
        receipt: &PathReceipt,
    ) -> io::Result<Arc<NativeDirectory>> {
        let parent = self
            .target
            .parent()
            .ok_or_else(|| io::Error::other("link target has no parent"))?;
        let root = self.boundary.as_deref().unwrap_or(Path::new("/"));
        let relative = parent
            .strip_prefix(root)
            .map_err(|_| io::Error::other("link target is outside the copied data root"))?;
        let mut directory = NativeDirectory::open(root)?;
        let scoped = self.boundary.is_some();
        for (depth, part) in relative.components().enumerate() {
            if depth >= 128 {
                return Err(io::Error::other("link parent depth exceeds128"));
            }
            let Component::Normal(name) = part else {
                if part == Component::CurDir {
                    continue;
                }
                return Err(io::Error::other("link parent escapes its root"));
            };
            directory = match directory.child(name, scoped) {
                Ok(child) => child,
                Err(error) if error.kind() == ErrorKind::NotFound && create => {
                    let mut staged = PathReceiptOps(receipt).private(directory.clone())?;
                    match staged.parent.move_exclusive(&staged.name, &directory, name) {
                        Ok(()) => {
                            staged.private = false;
                            let child = staged.directory.clone();
                            let owned = OwnedDirectory {
                                parent: directory.clone(),
                                name: name.to_os_string(),
                                directory: child.clone(),
                                private: false,
                                cleanup: Weak::new(),
                            };
                            PathReceiptOps(receipt).directory(owned);
                            child
                        }
                        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                            directory.child(name, scoped)?
                        }
                        Err(error) => return Err(error),
                    }
                }
                Err(error) => return Err(error),
            };
            if BlockingCancellation::canceled() {
                return Err(io::Error::other("link parent creation canceled"));
            }
        }
        Ok(directory)
    }

    pub(super) fn matches(
        &self,
        directory: &NativeDirectory,
        name: &std::ffi::OsStr,
        original_parent: &NativeDirectory,
    ) -> Result<bool, String> {
        let link = match directory.read_link(name) {
            Ok(link) => link,
            Err(error) if error.kind() == ErrorKind::InvalidInput => return Ok(false),
            Err(error) => return Err(error.to_string()),
        };
        let resolved = if link.is_absolute() {
            link
        } else {
            original_parent
                .location()
                .map_err(|error| error.to_string())?
                .join(link)
        };
        Ok(vmux_path::PathIdentity::resolve(resolved)
            == vmux_path::PathIdentity::resolve(&self.source))
    }

    pub(super) fn relative(from: &Path, to: &Path) -> PathBuf {
        let left: Vec<_> = from.components().collect();
        let right: Vec<_> = to.components().collect();
        let mut shared = 0;
        while shared < left.len() && shared < right.len() && left[shared] == right[shared] {
            shared += 1;
        }
        let mut result = PathBuf::new();
        for _ in shared..left.len() {
            result.push("..");
        }
        for part in &right[shared..] {
            result.push(part.as_os_str());
        }
        result
    }
}
