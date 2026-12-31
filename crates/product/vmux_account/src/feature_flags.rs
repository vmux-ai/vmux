#[cfg(not(target_os = "ios"))]
pub use host::FeatureHostPlugin;
#[cfg(not(target_os = "ios"))]
pub use vmux_flag::http::AdminEndpoint as Endpoint;

pub const FEATURES_PAGE_URL: &str = "vmux://features/";

pub mod administration;
#[cfg(not(target_os = "ios"))]
mod host;
pub mod state;
