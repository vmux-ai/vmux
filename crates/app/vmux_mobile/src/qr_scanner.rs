#[cfg(target_os = "ios")]
pub use capture::ScannerSupport;
#[cfg(not(target_os = "ios"))]
pub use unsupported::UnsupportedScanner as ScannerSupport;

#[cfg(target_os = "ios")]
mod capture;
#[cfg(target_os = "ios")]
mod controller;
#[cfg(not(target_os = "ios"))]
mod unsupported;
