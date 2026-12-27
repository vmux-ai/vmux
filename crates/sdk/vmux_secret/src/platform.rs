#[cfg(target_os = "linux")]
pub(crate) use linux::PlatformSecretPlugin;
#[cfg(target_os = "macos")]
pub(crate) use macos::PlatformSecretPlugin;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use other::PlatformSecretPlugin;
#[cfg(target_os = "windows")]
pub(crate) use windows::PlatformSecretPlugin;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod other;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub(crate) struct ScopedService(pub(crate) String);

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
impl From<(&str, &str)> for ScopedService {
    fn from((namespace, service): (&str, &str)) -> Self {
        let trimmed = namespace.trim();
        if trimmed.is_empty() {
            Self(service.to_string())
        } else {
            Self(format!("{trimmed}:{service}"))
        }
    }
}
