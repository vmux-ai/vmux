use std::io;
use std::path::Path;
use std::process::Command;

use super::{MachineCommand, NativeBackendSupport, NativeVmRun};
use crate::Settings;

impl TryFrom<(&Path, &Settings, &Path)> for MachineCommand {
    type Error = io::Error;

    fn try_from((helper, _settings, configuration): (&Path, &Settings, &Path)) -> io::Result<Self> {
        let mut command = Command::new(helper);
        command.arg("native").arg(configuration);
        Ok(Self(command))
    }
}

impl TryFrom<()> for NativeBackendSupport {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the native VM backend currently requires Apple Silicon macOS",
        ))
    }
}

impl TryFrom<Settings> for NativeVmRun {
    type Error = io::Error;

    fn try_from(_settings: Settings) -> io::Result<Self> {
        NativeBackendSupport::try_from(())?;
        Ok(Self)
    }
}
