#[cfg(not(target_os = "ios"))]
pub(crate) use fallback::QrScannerHost;
#[cfg(target_os = "ios")]
pub(crate) use ios::QrScannerHost;

#[cfg(not(target_os = "ios"))]
mod fallback;
#[cfg(target_os = "ios")]
mod ios;
