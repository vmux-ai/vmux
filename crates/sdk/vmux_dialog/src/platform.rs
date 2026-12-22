use crate::model::{
    AlertDialogOutcome, AlertDialogRequest, FileDialogOutcome, OpenFileDialogRequest,
    SaveFileDialogRequest,
};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod other;

#[cfg(target_os = "macos")]
pub(crate) type Host = macos::Platform;
#[cfg(not(target_os = "macos"))]
pub(crate) type Host = other::Platform;

pub(crate) trait DialogPlatform {
    fn open_file(request: &OpenFileDialogRequest) -> FileDialogOutcome;

    fn save_file(request: &SaveFileDialogRequest) -> FileDialogOutcome;

    fn alert(request: &AlertDialogRequest) -> AlertDialogOutcome;
}
