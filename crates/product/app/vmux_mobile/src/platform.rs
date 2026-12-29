#[cfg(not(target_os = "ios"))]
pub(crate) use fallback::PlatformQrPlugin;
#[cfg(target_os = "ios")]
pub(crate) use ios::PlatformQrPlugin;

#[cfg(not(target_os = "ios"))]
mod fallback;
#[cfg(target_os = "ios")]
mod ios;
