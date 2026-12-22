use crate::backend::DisplaySnapshot;

#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(not(target_os = "macos"))]
pub(crate) use other::Host;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod other;

pub(crate) trait DisplayPlatform {
    fn query_displays() -> Vec<DisplaySnapshot>;
}
