#![allow(clippy::type_complexity)]

pub use cli::McpCliPlugin;
pub use disclosure::ToolDisclosureMode;

#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

mod bridge;
mod cli;
pub mod disclosure;
pub mod host_quote;
pub mod protocol;
mod request;
