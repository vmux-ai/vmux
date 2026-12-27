#[cfg(target_os = "linux")]
pub(crate) use linux::{NativeAssertionGuard, PlatformPowerPlugin};
#[cfg(target_os = "macos")]
pub(crate) use macos::{NativeAssertionGuard, PlatformPowerPlugin};
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) use other::{NativeAssertionGuard, PlatformPowerPlugin};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod other;
