use super::DialogPlatform;
use crate::model::{
    AlertDialogOutcome, AlertDialogRequest, FileDialogOutcome, OpenFileDialogRequest,
    SaveFileDialogRequest,
};

pub(crate) struct Platform;

impl DialogPlatform for Platform {
    fn open_file(_request: &OpenFileDialogRequest) -> FileDialogOutcome {
        FileDialogOutcome {
            paths: Vec::new(),
            cancelled: false,
            error: Some("native file dialogs are not supported on this platform".to_string()),
        }
    }

    fn save_file(_request: &SaveFileDialogRequest) -> FileDialogOutcome {
        FileDialogOutcome {
            paths: Vec::new(),
            cancelled: false,
            error: Some("native save dialogs are not supported on this platform".to_string()),
        }
    }

    fn alert(_request: &AlertDialogRequest) -> AlertDialogOutcome {
        AlertDialogOutcome {
            button_index: None,
            cancelled: false,
            error: Some("native alert dialogs are not supported on this platform".to_string()),
        }
    }
}
