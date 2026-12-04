use crate::dialog::{
    DialogButtons, DialogLevel, FilePickRequest, FilePickResult, FolderPickRequest,
    FolderPickResult, MessageDialogRequest, MessageDialogResult,
};

pub(crate) struct NativeDialog;

impl NativeDialog {
    pub(crate) async fn pick_folder(
        request: FolderPickRequest,
    ) -> Result<FolderPickResult, String> {
        #[cfg(not(target_os = "ios"))]
        {
            let mut dialog = rfd::AsyncFileDialog::new();
            if let Some(title) = request.title {
                dialog = dialog.set_title(title);
            }
            if let Some(directory) = request.directory
                && directory.is_dir()
            {
                dialog = dialog.set_directory(directory);
            }
            let selected = dialog
                .pick_folder()
                .await
                .map(|folder| folder.path().to_path_buf());
            Ok(FolderPickResult(selected))
        }
        #[cfg(target_os = "ios")]
        {
            let _ = request;
            Ok(FolderPickResult(None))
        }
    }

    pub(crate) async fn pick_files(request: FilePickRequest) -> Result<FilePickResult, String> {
        #[cfg(not(target_os = "ios"))]
        {
            let mut dialog = rfd::AsyncFileDialog::new();
            if let Some(title) = request.title {
                dialog = dialog.set_title(title);
            }
            if let Some(directory) = request.directory
                && directory.is_dir()
            {
                dialog = dialog.set_directory(directory);
            }
            let paths = if request.multiple {
                dialog
                    .pick_files()
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|file| file.path().to_path_buf())
                    .collect()
            } else {
                dialog
                    .pick_file()
                    .await
                    .map(|file| vec![file.path().to_path_buf()])
                    .unwrap_or_default()
            };
            Ok(FilePickResult(paths))
        }
        #[cfg(target_os = "ios")]
        {
            let _ = request;
            Ok(FilePickResult(Vec::new()))
        }
    }

    pub(crate) async fn show_message(
        request: MessageDialogRequest,
    ) -> Result<MessageDialogResult, String> {
        #[cfg(not(target_os = "ios"))]
        {
            let buttons = Self::buttons(request.buttons);
            let result = rfd::AsyncMessageDialog::new()
                .set_level(Self::level(request.level))
                .set_title(request.title)
                .set_description(request.description)
                .set_buttons(buttons)
                .show()
                .await;
            Ok(MessageDialogResult(Self::accepted(request.buttons, result)))
        }
        #[cfg(target_os = "ios")]
        {
            let _ = request;
            Ok(MessageDialogResult(false))
        }
    }

    pub(crate) fn show_message_blocking(request: MessageDialogRequest) -> bool {
        #[cfg(not(target_os = "ios"))]
        {
            let result = rfd::MessageDialog::new()
                .set_level(Self::level(request.level))
                .set_title(request.title)
                .set_description(request.description)
                .set_buttons(Self::buttons(request.buttons))
                .show();
            Self::accepted(request.buttons, result)
        }
        #[cfg(target_os = "ios")]
        {
            let _ = request;
            false
        }
    }

    #[cfg(not(target_os = "ios"))]
    fn level(level: DialogLevel) -> rfd::MessageLevel {
        match level {
            DialogLevel::Info => rfd::MessageLevel::Info,
            DialogLevel::Warning => rfd::MessageLevel::Warning,
            DialogLevel::Error => rfd::MessageLevel::Error,
        }
    }

    #[cfg(not(target_os = "ios"))]
    fn buttons(buttons: DialogButtons) -> rfd::MessageButtons {
        match buttons {
            DialogButtons::Ok => rfd::MessageButtons::Ok,
            DialogButtons::OkCancel => rfd::MessageButtons::OkCancel,
            DialogButtons::YesNo => rfd::MessageButtons::YesNo,
        }
    }

    #[cfg(not(target_os = "ios"))]
    fn accepted(buttons: DialogButtons, result: rfd::MessageDialogResult) -> bool {
        match buttons {
            DialogButtons::Ok | DialogButtons::OkCancel => {
                matches!(result, rfd::MessageDialogResult::Ok)
            }
            DialogButtons::YesNo => matches!(result, rfd::MessageDialogResult::Yes),
        }
    }
}
