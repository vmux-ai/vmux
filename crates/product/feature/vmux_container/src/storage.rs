use std::process::Command;

pub(crate) struct LocalCommand(pub(crate) Command);

impl From<&str> for LocalCommand {
    fn from(program: &str) -> Self {
        Self(Command::new(program))
    }
}
