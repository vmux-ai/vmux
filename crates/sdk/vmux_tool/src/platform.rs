use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use vmux_path::{LexicalPath, PathIdentity};

#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;
#[cfg(any(target_os = "windows", test))]
mod win32_spec;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) struct NonblockApplied(pub(crate) ());

pub(crate) struct NofollowNonblockApplied(pub(crate) ());

pub(crate) struct DeviceInode(pub(crate) (u64, u64));

pub(crate) struct ExclusiveMove(pub(crate) ());

pub(crate) struct OpenedDirectory(pub(crate) File);

pub(crate) struct OpenedChildDirectory(pub(crate) File);

pub(crate) struct OpenedEntry(pub(crate) File);

pub(crate) struct PrivateSubdirCreated(pub(crate) ());

pub(crate) struct ExclusiveRenameAt(pub(crate) ());

pub(crate) struct UnlinkedAt(pub(crate) ());

pub(crate) struct LinkTargetAt(pub(crate) PathBuf);

pub(crate) struct DirectoryLocation(pub(crate) PathBuf);

pub(crate) struct SameFile(pub(crate) bool);

pub(crate) struct SymlinkedAt(pub(crate) ());

pub(crate) struct ResolvedExecutable(pub(crate) Option<PathBuf>);

pub(crate) struct PreparedCommand(pub(crate) Command);

pub(crate) struct ScopedSourcePath(pub(crate) PathBuf);

#[cfg(not(target_os = "windows"))]
impl From<&str> for ResolvedExecutable {
    fn from(program: &str) -> Self {
        Self(
            vmux_path::Executable::try_from(program)
                .ok()
                .map(PathBuf::from),
        )
    }
}

#[cfg(not(target_os = "windows"))]
impl From<(&Path, &[String])> for PreparedCommand {
    fn from((program, arguments): (&Path, &[String])) -> Self {
        let mut command = Command::new(program);
        command.args(arguments);
        Self(command)
    }
}

impl TryFrom<(&Path, &Path)> for ScopedSourcePath {
    type Error = String;

    fn try_from((source, root): (&Path, &Path)) -> Result<Self, Self::Error> {
        let mut candidate = source.to_path_buf();
        let mut resolved_source = None;
        for _ in 0..128 {
            let mut replacement = None;
            for ancestor in candidate.ancestors() {
                let suffix = candidate
                    .strip_prefix(ancestor)
                    .map_err(|error| error.to_string())?;
                match ancestor.canonicalize() {
                    Ok(resolved) => {
                        resolved_source = Some(PathBuf::from(PathIdentity::from(LexicalPath(
                            (resolved.join(suffix)).as_ref(),
                        ))));
                        break;
                    }
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::NotFound | ErrorKind::NotADirectory
                        ) => {}
                    Err(error) => return Err(error.to_string()),
                }
                match fs::symlink_metadata(ancestor) {
                    Ok(metadata) if metadata.is_symlink() => {
                        let destination =
                            fs::read_link(ancestor).map_err(|error| error.to_string())?;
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
            if resolved_source.is_some() {
                break;
            }
            let Some(replacement) = replacement else {
                return Err("link source has no resolvable ancestor".into());
            };
            candidate = replacement;
        }
        let resolved_source = resolved_source
            .ok_or_else(|| "link source symlink expansion exceeds 128".to_string())?;
        let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
        if !resolved_source.starts_with(&canonical_root) {
            return Err("link source resolves outside the isolated data root".into());
        }
        Ok(Self(resolved_source))
    }
}
