#[cfg(all(not(target_os = "ios"), not(target_os = "macos"), test))]
pub(crate) use fallback::FallbackKeyboardPlugin as KeyboardPlatformPlugin;
#[cfg(target_os = "macos")]
pub(crate) use macos::MacosKeyboardPlugin as KeyboardPlatformPlugin;

#[cfg(all(not(target_os = "ios"), not(target_os = "macos"), test))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
