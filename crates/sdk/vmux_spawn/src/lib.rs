pub use driver::git::{GIT_ISOLATED_ENV_VARS, scrub_git_env};

#[cfg(unix)]
pub use driver::bounded::{BoundedOutput, BoundedProcess, BoundedProcessOptions, ProcessError};
#[cfg(unix)]
pub use driver::process_group::{Descriptors, OwnedProcessGroup, ProcessGroup, Reaper};

mod driver;
