use std::path::PathBuf;

use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSModalResponseCancel, NSModalResponseOK,
    NSOpenPanel, NSSavePanel,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSString, NSURL};

use super::{NativeAlertDialogOutcome, NativeFileDialogOutcome};
use crate::dialog::model::{
    AlertDialogOutcome, AlertDialogRequest, AlertKind, DialogError, FileDialogOutcome,
    OpenFileDialogRequest, SaveFileDialogRequest,
};

impl From<&OpenFileDialogRequest> for NativeFileDialogOutcome {
    fn from(request: &OpenFileDialogRequest) -> Self {
        let Some(mtm) = MainThreadMarker::new() else {
            return Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: false,
                error: Some(DialogError::MainThreadRequired),
            });
        };
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseFiles(!request.pick_directories);
        panel.setCanChooseDirectories(request.pick_directories);
        panel.setAllowsMultipleSelection(request.multiple);
        if let Some(title) = &request.title {
            panel.setTitle(Some(&NSString::from_str(title)));
        }
        if let Some(directory) = &request.directory {
            let dir_str = NSString::from_str(&directory.to_string_lossy());
            let dir_url = NSURL::fileURLWithPath_isDirectory(&dir_str, true);
            panel.setDirectoryURL(Some(&dir_url));
        }
        let extensions: Vec<_> = request
            .filters
            .iter()
            .flat_map(|filter| filter.extensions.iter())
            .map(|ext| NSString::from_str(ext))
            .collect();
        if !extensions.is_empty() {
            let allowed = NSArray::from_retained_slice(&extensions);
            #[allow(deprecated)]
            panel.setAllowedFileTypes(Some(&allowed));
        }
        let response = panel.runModal();
        if response == NSModalResponseOK {
            let urls = panel.URLs();
            let mut paths = Vec::new();
            for url in urls.iter() {
                if let Some(path) = url.path() {
                    paths.push(PathBuf::from(path.to_string()));
                }
            }
            Self(FileDialogOutcome {
                paths,
                cancelled: false,
                error: None,
            })
        } else if response == NSModalResponseCancel {
            Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: true,
                error: None,
            })
        } else {
            Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: false,
                error: Some(DialogError::PlatformFailed {
                    operation: "macOS open panel".to_string(),
                    message: format!("aborted with code {response}"),
                }),
            })
        }
    }
}

impl From<&SaveFileDialogRequest> for NativeFileDialogOutcome {
    fn from(request: &SaveFileDialogRequest) -> Self {
        let Some(mtm) = MainThreadMarker::new() else {
            return Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: false,
                error: Some(DialogError::MainThreadRequired),
            });
        };
        let panel = NSSavePanel::savePanel(mtm);
        if let Some(title) = &request.title {
            panel.setTitle(Some(&NSString::from_str(title)));
        }
        if let Some(directory) = &request.directory {
            let dir_str = NSString::from_str(&directory.to_string_lossy());
            let dir_url = NSURL::fileURLWithPath_isDirectory(&dir_str, true);
            panel.setDirectoryURL(Some(&dir_url));
        }
        if let Some(default_name) = &request.default_name {
            panel.setNameFieldStringValue(&NSString::from_str(default_name));
        }
        let extensions: Vec<_> = request
            .filters
            .iter()
            .flat_map(|filter| filter.extensions.iter())
            .map(|ext| NSString::from_str(ext))
            .collect();
        if !extensions.is_empty() {
            let allowed = NSArray::from_retained_slice(&extensions);
            #[allow(deprecated)]
            panel.setAllowedFileTypes(Some(&allowed));
        }
        let response = panel.runModal();
        if response == NSModalResponseOK {
            let paths = panel
                .URL()
                .and_then(|url| url.path())
                .map(|path| vec![PathBuf::from(path.to_string())])
                .unwrap_or_default();
            Self(FileDialogOutcome {
                paths,
                cancelled: false,
                error: None,
            })
        } else if response == NSModalResponseCancel {
            Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: true,
                error: None,
            })
        } else {
            Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: false,
                error: Some(DialogError::PlatformFailed {
                    operation: "macOS save panel".to_string(),
                    message: format!("aborted with code {response}"),
                }),
            })
        }
    }
}

impl From<&AlertDialogRequest> for NativeAlertDialogOutcome {
    fn from(request: &AlertDialogRequest) -> Self {
        let Some(mtm) = MainThreadMarker::new() else {
            return Self(AlertDialogOutcome {
                button_index: None,
                cancelled: false,
                error: Some(DialogError::MainThreadRequired),
            });
        };
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&NSString::from_str(&request.title));
        alert.setInformativeText(&NSString::from_str(&request.message));
        let style = match request.kind {
            AlertKind::Info => NSAlertStyle::Informational,
            AlertKind::Warning => NSAlertStyle::Warning,
            AlertKind::Error => NSAlertStyle::Critical,
        };
        alert.setAlertStyle(style);
        for label in &request.buttons {
            alert.addButtonWithTitle(&NSString::from_str(label));
        }
        let response = alert.runModal();
        if response == NSModalResponseCancel {
            Self(AlertDialogOutcome {
                button_index: None,
                cancelled: true,
                error: None,
            })
        } else if response >= NSAlertFirstButtonReturn {
            let index = (response - NSAlertFirstButtonReturn) as usize;
            Self(AlertDialogOutcome {
                button_index: Some(index),
                cancelled: false,
                error: None,
            })
        } else {
            Self(AlertDialogOutcome {
                button_index: None,
                cancelled: false,
                error: Some(DialogError::PlatformFailed {
                    operation: "macOS alert".to_string(),
                    message: format!("aborted with code {response}"),
                }),
            })
        }
    }
}
