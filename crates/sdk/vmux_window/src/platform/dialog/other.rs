use super::{NativeAlertDialogOutcome, NativeFileDialogOutcome};
use crate::dialog::model::{
    AlertDialogOutcome, AlertDialogRequest, DialogError, DialogKind, FileDialogOutcome,
    OpenFileDialogRequest, SaveFileDialogRequest,
};

impl From<&OpenFileDialogRequest> for NativeFileDialogOutcome {
    fn from(_request: &OpenFileDialogRequest) -> Self {
        Self(FileDialogOutcome {
            paths: Vec::new(),
            cancelled: false,
            error: Some(DialogError::UnsupportedPlatform {
                kind: DialogKind::OpenFile,
            }),
        })
    }
}

impl From<&SaveFileDialogRequest> for NativeFileDialogOutcome {
    fn from(_request: &SaveFileDialogRequest) -> Self {
        Self(FileDialogOutcome {
            paths: Vec::new(),
            cancelled: false,
            error: Some(DialogError::UnsupportedPlatform {
                kind: DialogKind::SaveFile,
            }),
        })
    }
}

impl From<&AlertDialogRequest> for NativeAlertDialogOutcome {
    fn from(_request: &AlertDialogRequest) -> Self {
        Self(AlertDialogOutcome {
            button_index: None,
            cancelled: false,
            error: Some(DialogError::UnsupportedPlatform {
                kind: DialogKind::Alert,
            }),
        })
    }
}
