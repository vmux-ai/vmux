pub use driver::git::{GIT_ISOLATED_ENV_VARS, GitEnv};

#[cfg(unix)]
pub use driver::bounded::{BoundedOutput, BoundedProcess, BoundedProcessOptions, ProcessError};
#[cfg(unix)]
pub use driver::process_group::{
    Descriptors, OwnedProcessGroup, OwnedProcessGroupIo, ProcessGroup, Reaper,
};

mod driver;
