pub use crate::git::{GIT_ISOLATED_ENV_VARS, GitEnv};
pub use crate::handle::{BoundedProcessOptions, ProcessError, Reaper};
#[cfg(unix)]
pub use unix::{
    BoundedOutput, BoundedProcess, Descriptors, OwnedProcessGroup, OwnedProcessGroupIo,
    ProcessAlive, ProcessGroup,
};
#[cfg(target_os = "windows")]
pub use windows::{
    BoundedOutput, BoundedProcess, Descriptors, OwnedProcessGroup, OwnedProcessGroupIo,
    ProcessAlive, ProcessGroup,
};

#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(unix)]
mod unix;
#[cfg(any(target_os = "windows", test))]
mod win32_spec;
#[cfg(target_os = "windows")]
mod windows;
