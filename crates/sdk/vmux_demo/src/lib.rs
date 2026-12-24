pub use demo::{DemoEnvConfig, DemoOptions, DemoPlugin, DemoRunCompleted, DemoRunRequest};
pub use screenshot::{ScreenshotOptions, ScreenshotRequest, StudioScreenshotPlan};

pub mod demo;
pub(crate) mod platform;
pub mod screenshot;
pub(crate) mod storage;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
