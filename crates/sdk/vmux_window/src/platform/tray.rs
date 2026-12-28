#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod other;

#[cfg(target_os = "macos")]
pub(crate) type NativeTrayHandle = macos::Handle;
#[cfg(not(target_os = "macos"))]
pub(crate) type NativeTrayHandle = other::Handle;

#[derive(Clone, Copy)]
pub(crate) struct TrayUpdated(pub(crate) ());

#[derive(Clone, Copy)]
pub(crate) struct TrayIconImageApplied(pub(crate) ());

#[derive(Clone, Copy)]
pub(crate) struct TrayRemoved(pub(crate) ());
