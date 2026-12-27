use vmux_ecs::channel::MessageSender;

use crate::model::{IconImage, InjectTrayMenuClick, TrayIcon};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod other;

#[cfg(target_os = "macos")]
pub(crate) type Host = macos::Platform;
#[cfg(not(target_os = "macos"))]
pub(crate) type Host = other::Platform;

#[cfg(target_os = "macos")]
pub(crate) type NativeTrayHandle = macos::Handle;
#[cfg(not(target_os = "macos"))]
pub(crate) type NativeTrayHandle = other::Handle;

pub(crate) trait TrayPlatform {
    fn create_tray(
        icon: &TrayIcon,
        image: Option<&IconImage>,
        sender: &MessageSender<InjectTrayMenuClick>,
    ) -> Option<NativeTrayHandle>;

    fn update_tray(handle: &mut NativeTrayHandle, icon: &TrayIcon, image: Option<&IconImage>);

    fn set_icon_image(handle: &mut NativeTrayHandle, image: &IconImage);

    fn remove_tray(handle: NativeTrayHandle);
}
