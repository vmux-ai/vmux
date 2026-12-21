pub use git::{GIT_ISOLATED_ENV_VARS, GitEnv};
#[cfg(unix)]
pub use handle::{BoundedProcessOptions, ProcessError, Reaper};
#[cfg(unix)]
pub use unix::{
    BoundedOutput, BoundedProcess, Descriptors, OwnedProcessGroup, OwnedProcessGroupIo,
    ProcessGroup,
};

mod git;
#[cfg(unix)]
mod handle;
#[cfg(unix)]
mod unix;
