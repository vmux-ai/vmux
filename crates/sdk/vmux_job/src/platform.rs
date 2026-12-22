pub use crate::git::{GIT_ISOLATED_ENV_VARS, GitEnv};
pub use crate::handle::{BoundedProcessOptions, ProcessError, Reaper};
#[cfg(unix)]
pub use unix::{
    BoundedOutput, BoundedProcess, Descriptors, OwnedProcessGroup, OwnedProcessGroupIo,
    ProcessGroup,
};

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;
