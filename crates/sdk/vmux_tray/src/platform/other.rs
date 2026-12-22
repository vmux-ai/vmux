use super::TrayPlatform;
use crate::model::TrayIcon;

#[derive(Debug)]
pub(crate) struct Handle;

pub(crate) struct Platform;

impl TrayPlatform for Platform {
    fn create_tray(_icon: &TrayIcon) -> Option<Handle> {
        None
    }

    fn update_tray(_handle: &mut Handle, _icon: &TrayIcon) {}

    fn remove_tray(_handle: Handle) {}
}
