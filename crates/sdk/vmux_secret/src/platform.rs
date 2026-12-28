use zeroize::Zeroizing;

#[cfg(all(feature = "ecs", target_os = "linux"))]
pub(crate) use linux::PlatformSecretPlugin;
#[cfg(all(feature = "ecs", target_os = "macos"))]
pub(crate) use macos::PlatformSecretPlugin;
#[cfg(all(
    feature = "ecs",
    not(any(target_os = "macos", target_os = "linux", target_os = "windows"))
))]
pub(crate) use other::PlatformSecretPlugin;
#[cfg(all(feature = "ecs", target_os = "windows"))]
pub(crate) use windows::PlatformSecretPlugin;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod other;
#[cfg(target_os = "windows")]
mod windows;

pub struct KeychainBytes(pub Option<Zeroizing<Vec<u8>>>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeychainStored;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeychainExists(pub bool);

#[cfg(all(
    feature = "ecs",
    any(target_os = "macos", target_os = "linux", target_os = "windows")
))]
pub(crate) struct ScopedService(pub(crate) String);

#[cfg(all(
    feature = "ecs",
    any(target_os = "macos", target_os = "linux", target_os = "windows")
))]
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
