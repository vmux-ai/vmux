use super::DialogPlatform;
use crate::model::{
    AlertDialogOutcome, AlertDialogRequest, DialogError, DialogKind, FileDialogOutcome,
    OpenFileDialogRequest, SaveFileDialogRequest,
};

pub(crate) struct Platform;

impl DialogPlatform for Platform {
    fn open_file(_request: &OpenFileDialogRequest) -> FileDialogOutcome {
        FileDialogOutcome {
            paths: Vec::new(),
            cancelled: false,
            error: Some(DialogError::UnsupportedPlatform {
                kind: DialogKind::OpenFile,
            }),
        }
    }

    fn save_file(_request: &SaveFileDialogRequest) -> FileDialogOutcome {
        FileDialogOutcome {
            paths: Vec::new(),
            cancelled: false,
            error: Some(DialogError::UnsupportedPlatform {
                kind: DialogKind::SaveFile,
            }),
        }
    }

    fn alert(_request: &AlertDialogRequest) -> AlertDialogOutcome {
        AlertDialogOutcome {
            button_index: None,
            cancelled: false,
            error: Some(DialogError::UnsupportedPlatform {
                kind: DialogKind::Alert,
            }),
        }
    }
}
