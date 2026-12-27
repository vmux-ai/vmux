#[cfg(all(ui, feature = "ui", not(target_os = "macos")))]
pub(crate) use fallback::USES_NATIVE_BOOKMARK_CONTEXT_MENU;
#[cfg(all(feature = "host", not(target_os = "macos")))]
pub(crate) use fallback::{
    DEFAULT_WINDOW_BACKGROUND, PlatformWindowButtonsPlugin, SUPPORTS_WINDOW_BUTTONS,
};
#[cfg(all(ui, feature = "ui", target_os = "macos"))]
pub(crate) use macos::USES_NATIVE_BOOKMARK_CONTEXT_MENU;
#[cfg(all(feature = "host", target_os = "macos"))]
pub(crate) use macos::{
    DEFAULT_WINDOW_BACKGROUND, PlatformWindowButtonsPlugin, SUPPORTS_WINDOW_BUTTONS,
};

#[cfg(not(target_os = "macos"))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
