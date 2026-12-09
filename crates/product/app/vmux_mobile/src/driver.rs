#[cfg(target_os = "ios")]
pub use capture::QrScannerHost;
#[cfg(not(target_os = "ios"))]
pub use unsupported::QrScannerHost;

#[cfg(target_os = "ios")]
mod capture;
#[cfg(target_os = "ios")]
mod controller;
#[cfg(not(target_os = "ios"))]
mod unsupported;
