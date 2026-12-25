use std::ffi::OsStr;
use std::process::Command;

pub(crate) struct LocalCommand(Command);

impl LocalCommand {
    pub(crate) fn command(program: impl AsRef<OsStr>) -> Command {
        Self(Command::new(program)).0
    }
}
