use crate::model::{
    AlertDialogOutcome, AlertDialogRequest, FileDialogOutcome, OpenFileDialogRequest,
    SaveFileDialogRequest,
};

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

#[cfg(target_os = "linux")]
pub(crate) type Host = linux::Platform;
#[cfg(target_os = "macos")]
pub(crate) type Host = macos::Platform;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub(crate) type Host = other::Platform;
#[cfg(target_os = "windows")]
pub(crate) type Host = windows::Platform;

pub(crate) trait DialogPlatform {
    fn open_file(request: &OpenFileDialogRequest) -> FileDialogOutcome;

    fn save_file(request: &SaveFileDialogRequest) -> FileDialogOutcome;

    fn alert(request: &AlertDialogRequest) -> AlertDialogOutcome;
}
