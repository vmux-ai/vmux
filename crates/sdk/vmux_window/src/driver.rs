#[cfg(feature = "diagnostics")]
pub mod diagnostics;
#[cfg(all(feature = "notify", target_os = "macos"))]
pub(crate) mod notify;
