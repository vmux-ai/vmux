use crate::{PowerState, SleepBlockKind};

#[cfg(target_os = "linux")]
pub(crate) use linux::{NativeAssertionGuard, Platform as Host};
#[cfg(target_os = "macos")]
pub(crate) use macos::{NativeAssertionGuard, Platform as Host};
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) use other::{NativeAssertionGuard, Platform as Host};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod other;

pub(crate) trait PowerPlatform {
    fn acquire_assertion(
        kind: SleepBlockKind,
        reason: &str,
    ) -> Result<NativeAssertionGuard, String>;

    fn read_state() -> PowerState;
}
