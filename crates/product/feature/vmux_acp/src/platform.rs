#[cfg(feature = "app")]
use std::fs::{File, OpenOptions};
#[cfg(any(feature = "app", feature = "service"))]
use std::fs::{Metadata, ReadDir};
#[cfg(any(feature = "app", feature = "service"))]
use std::io;
#[cfg(any(feature = "app", feature = "service"))]
use std::path::Path;
#[cfg(feature = "service")]
use std::path::PathBuf;
#[cfg(any(feature = "app", feature = "service"))]
use std::process::{Command, Stdio};

#[cfg(feature = "service")]
use crate::acp::transport::sandbox::{SandboxFailure, SandboxWrapped, TerminalSandbox};

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) use unix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;

pub(crate) trait AcpPlatform {
    #[cfg(any(feature = "app", feature = "service"))]
    fn symlink_metadata(path: &Path) -> io::Result<Metadata> {
        std::fs::symlink_metadata(path)
    }

    #[cfg(any(feature = "app", feature = "service"))]
    fn read_dir(path: &Path) -> io::Result<ReadDir> {
        std::fs::read_dir(path)
    }

    #[cfg(any(feature = "app", feature = "service"))]
    fn create_dir_all(path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    #[cfg(feature = "service")]
    fn configure_agent_process_group(command: &mut Command);

    #[cfg(feature = "service")]
    fn wrap_terminal_sandbox(
        sandbox: &TerminalSandbox,
        command: String,
        args: Vec<String>,
    ) -> Result<SandboxWrapped, SandboxFailure>;

    #[cfg(feature = "service")]
    fn build_acp_command(
        command: &str,
        args: &[String],
        env: Vec<(String, String)>,
        cwd: PathBuf,
    ) -> tokio::process::Command {
        let mut launch = tokio::process::Command::new(command);
        vmux_process::LoginShellEnvironment::apply_isolation(launch.as_std_mut());
        launch
            .args(args)
            .envs(env)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        vmux_process::LoginShellEnvironment::protect_isolated_configuration(launch.as_std_mut());
        launch
    }

    #[cfg(feature = "service")]
    fn build_catalog_command(
        command: &str,
        args: &[String],
        env: Vec<(String, String)>,
        cwd: PathBuf,
    ) -> tokio::process::Command {
        let mut launch = tokio::process::Command::new(command);
        launch
            .args(args)
            .env_clear()
            .envs(env)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        launch
    }

    #[cfg(feature = "app")]
    fn apply_regular_readonly_flags(options: &mut OpenOptions);

    #[cfg(feature = "app")]
    fn open_readonly(path: &Path) -> io::Result<File> {
        OpenOptions::new().read(true).open(path)
    }

    #[cfg(feature = "app")]
    fn open_regular_readonly(path: &Path) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.read(true);
        Self::apply_regular_readonly_flags(&mut options);
        let file = options.open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path must be a regular file",
            ));
        }
        Ok(file)
    }

    #[cfg(feature = "app")]
    fn open_regular_lock(path: &Path) -> io::Result<File> {
        vmux_path::FileLock::open_regular(path)
    }

    #[cfg(feature = "app")]
    fn file_metadata(file: &File) -> io::Result<Metadata> {
        file.metadata()
    }

    #[cfg(feature = "app")]
    fn metadata(path: &Path) -> io::Result<Metadata> {
        std::fs::metadata(path)
    }

    #[cfg(feature = "app")]
    fn rename(from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    #[cfg(feature = "app")]
    fn open_sqlite(path: &Path, read_write: bool) -> Result<rusqlite::Connection, rusqlite::Error> {
        let mode = if read_write {
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
        } else {
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
        };
        rusqlite::Connection::open_with_flags(
            path,
            mode | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
                | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
    }

    #[cfg(feature = "app")]
    fn spawn_history_reader(program: &Path, args: &[&str]) -> io::Result<std::process::Child> {
        Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
    }

    #[cfg(feature = "app")]
    fn file_identity(path: &Path, metadata: &Metadata) -> Result<String, String>;

    #[cfg(feature = "app")]
    fn supports_credential_storage() -> bool;

    #[cfg(feature = "app")]
    fn has_credential(variable: &str) -> bool;

    #[cfg(feature = "app")]
    fn read_credential(application_data: &Path, variable: &str) -> Result<Option<String>, String>;

    #[cfg(feature = "app")]
    fn write_credential(variable: &str, value: &[u8]) -> Result<(), String>;
}
