use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(target_os = "linux")]
pub(crate) use linux::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
pub(crate) use unix::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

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

pub(crate) trait ToolPlatform {
    fn apply_nonblock(options: &mut OpenOptions);

    fn apply_nofollow_nonblock(options: &mut OpenOptions);

    fn file_device_and_inode(metadata: &Metadata) -> Result<(u64, u64), String>;

    fn move_exclusive(source: &Path, target: &Path) -> Result<(), String>;

    fn open_directory(path: &Path) -> io::Result<File>;

    fn open_child_directory(dir: &File, name: &OsStr, scoped: bool) -> io::Result<File>;

    fn open_entry(dir: &File, name: &OsStr) -> io::Result<File>;

    fn create_private_subdir(dir: &File, name: &OsStr) -> io::Result<()>;

    fn rename_exclusive_at(
        dir: &File,
        name: &OsStr,
        target: &File,
        destination: &OsStr,
    ) -> io::Result<()>;

    fn unlink_at(dir: &File, name: &OsStr, directory: bool) -> io::Result<()>;

    fn read_link_at(dir: &File, name: &OsStr) -> io::Result<PathBuf>;

    fn directory_location(dir: &File) -> io::Result<PathBuf>;

    fn same_file(left: &File, right: &File) -> io::Result<bool>;

    fn symlink_at(dir: &File, source: &Path, name: &OsStr) -> io::Result<()>;

    fn resolve_executable(program: &str) -> Option<PathBuf> {
        vmux_path::Executable::find(program).map(vmux_path::Executable::into_path)
    }

    fn prepare_command(program: &Path, arguments: &[String]) -> Command {
        let mut command = Command::new(program);
        command.args(arguments);
        command
    }

    fn resolve_scoped_source(source: &Path, root: &Path) -> Result<PathBuf, String> {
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
                        resolved_source = Some(PathBuf::from(vmux_path::PathIdentity::lexical(
                            resolved.join(suffix),
                        )));
                        break;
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
        Ok(resolved_source)
    }
}
