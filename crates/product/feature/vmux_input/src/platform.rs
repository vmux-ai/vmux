#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::FallbackKeyboardPlugin as KeyboardPlatformPlugin;
#[cfg(target_os = "macos")]
pub(crate) use macos::MacosKeyboardPlugin as KeyboardPlatformPlugin;

#[cfg(not(target_os = "macos"))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
