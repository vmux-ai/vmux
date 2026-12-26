pub use demo::review::{
    ChapterKeyframe, ChecklistItem, DemoReviewCompleted, DemoReviewEntry, DemoReviewError,
    DemoReviewOutcome, DemoReviewPack, DemoReviewPlugin, DemoReviewSpec, REVIEW_PACK_FILE_NAME,
    ScreenshotReviewEntry,
};
pub use demo::{
    DemoEnvConfig, DemoOptions, DemoPlugin, DemoRunCompleted, DemoRunSpec, DemoRunSpecTemplate,
};
pub use screenshot::{ScreenshotOptions, ScreenshotRequest, StudioScreenshotPlan};

pub mod demo;
pub(crate) mod platform;
pub mod screenshot;
pub(crate) mod storage;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
