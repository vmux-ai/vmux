use std::io;
use std::path::Path;
use std::process::Command;

use super::VmPlatform;
use crate::Settings;

pub(crate) struct Platform;

impl VmPlatform for Platform {
    fn machine_command(
        helper: &Path,
        _settings: &Settings,
        configuration: &Path,
    ) -> io::Result<Command> {
        let mut command = Command::new(helper);
        command.arg("native").arg(configuration);
        Ok(command)
    }

    fn require_native_backend() -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the native VM backend currently requires Apple Silicon macOS",
        ))
    }

    fn run_native(_settings: Settings) -> io::Result<()> {
        Self::require_native_backend()
    }
}
