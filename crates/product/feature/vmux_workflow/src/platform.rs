use std::fs::OpenOptions;
use std::process::{Child, Command};

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

pub(crate) trait WorkflowPlatform {
    fn apply_regular_read_flags(options: &mut OpenOptions);
    fn configure_process_group(cmd: &mut Command);
    fn kill_process_tree(child: &mut Child);
}
