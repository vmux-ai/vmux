use std::ffi::OsStr;
use std::fs::{DirEntry, Metadata, OpenOptions};
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};

use bevy_ecs::prelude::Resource;

use crate::host::edit::command::EditCommand;
use crate::host::keymap::{KeyInput, Mods};

#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) use unix::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct EditorEnvConfig {
    pub pathext: Option<String>,
}

pub(crate) trait EditorPlatform {
    fn read_env_config() -> EditorEnvConfig {
        EditorEnvConfig::default()
    }

    fn apply_nonblock(options: &mut OpenOptions);

    fn same_file_entry(
        source: &Path,
        target: &Path,
        source_meta: &Metadata,
        target_meta: &Metadata,
    ) -> bool;

    fn run_linter_command(
        command: Command,
        timeout: Duration,
        max_output_bytes: usize,
    ) -> Option<Output>;

    fn prepare_lsp_command(
        program: &str,
        args: &[String],
        path_env: &OsStr,
        env: &EditorEnvConfig,
    ) -> Command {
        let _ = (path_env, env);
        let mut command = Command::new(program);
        command.args(args);
        command
    }

    fn open_external_command(path: &Path) -> Command;

    fn supports_native_video(path: &str) -> bool;

    fn vim_desktop_shortcut(input: &KeyInput) -> Option<Vec<EditCommand>>;

    fn vscode_gui_modifier(mods: &Mods) -> bool;

    fn vscode_platform_chord(input: &KeyInput) -> Option<Vec<EditCommand>>;

    fn read_bounded_regular(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> std::io::Result<Option<Vec<u8>>> {
        match vmux_path::BoundedFile::read_following_symlinks(path, max_bytes) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn read_bounded_utf8(path: impl AsRef<Path>, max_bytes: u64) -> std::io::Result<String> {
        vmux_path::BoundedFile::read_following_symlinks_to_string(path, max_bytes)
    }

    fn read_bounded_regular_utf8(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> std::io::Result<String> {
        vmux_path::BoundedFile::read_regular_to_string(path, max_bytes)
    }

    fn write_file(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        vmux_path::AtomicFile::write(path.as_ref(), contents.as_ref())
    }

    fn create_dir(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::create_dir(path)
    }

    fn remove_file(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::remove_file(path)
    }

    fn remove_dir_all(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::remove_dir_all(path)
    }

    fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::rename(from, to)
    }

    fn create_new(path: impl AsRef<Path>) -> std::io::Result<()> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map(|_| ())
    }

    fn read_dir(path: impl AsRef<Path>) -> std::io::Result<Vec<std::io::Result<DirEntry>>> {
        Ok(std::fs::read_dir(path)?.collect())
    }

    fn metadata(path: impl AsRef<Path>) -> std::io::Result<Metadata> {
        std::fs::metadata(path)
    }

    fn modified_at(path: &Path) -> Option<SystemTime> {
        Self::metadata(path).ok()?.modified().ok()
    }

    fn symlink_metadata(path: impl AsRef<Path>) -> std::io::Result<Metadata> {
        std::fs::symlink_metadata(path)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn bounded_reads_reject_fifo_symlink_and_oversized_files() {
        let dir = vmux_test::TestTempDir::new("vmux-ed-src-platform").unwrap();
        let fifo = dir.path().join("pipe.txt");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(Host::read_bounded_utf8(&fifo, 1024).is_err());
        assert!(Host::read_bounded_regular_utf8(&fifo, 1024).is_err());

        let regular = dir.path().join("ok.txt");
        std::fs::write(&regular, "hello").unwrap();
        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(&regular, &link).unwrap();
        assert!(Host::read_bounded_regular_utf8(&link, 1024).is_err());
        assert!(Host::read_bounded_utf8(&regular, 4).is_err());
        assert!(Host::read_bounded_regular_utf8(&regular, 4).is_err());
        assert_eq!(
            Host::read_bounded_regular_utf8(&regular, 5).unwrap(),
            "hello"
        );
    }
}
