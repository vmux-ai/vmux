use crate::model::TrayIcon;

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
    fn create_tray(icon: &TrayIcon) -> Option<NativeTrayHandle>;

    fn update_tray(handle: &mut NativeTrayHandle, icon: &TrayIcon);

    fn remove_tray(handle: NativeTrayHandle);
}
