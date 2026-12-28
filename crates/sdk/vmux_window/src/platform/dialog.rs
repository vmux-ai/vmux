use crate::dialog::model::{AlertDialogOutcome, FileDialogOutcome};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", test))]
mod linux_codec;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod other;
#[cfg(any(target_os = "windows", test))]
mod win32_codec;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) struct NativeFileDialogOutcome(pub(crate) FileDialogOutcome);

pub(crate) struct NativeAlertDialogOutcome(pub(crate) AlertDialogOutcome);
