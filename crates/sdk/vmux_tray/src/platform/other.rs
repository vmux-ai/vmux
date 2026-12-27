use vmux_ecs::channel::MessageSender;

use super::TrayPlatform;
use crate::model::{IconImage, InjectTrayMenuClick, TrayIcon};

#[derive(Debug)]
pub(crate) struct Handle;

pub(crate) struct Platform;

impl TrayPlatform for Platform {
    fn create_tray(
        _icon: &TrayIcon,
        _image: Option<&IconImage>,
        _sender: &MessageSender<InjectTrayMenuClick>,
    ) -> Option<Handle> {
        None
    }

    fn update_tray(_handle: &mut Handle, _icon: &TrayIcon, _image: Option<&IconImage>) {}

    fn set_icon_image(_handle: &mut Handle, _image: &IconImage) {}

    fn remove_tray(_handle: Handle) {}
}
