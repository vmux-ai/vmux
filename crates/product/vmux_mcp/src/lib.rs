#![allow(clippy::type_complexity)]

pub use cli::McpCliPlugin;
pub use disclosure::ToolDisclosureMode;

#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

mod cli;
pub mod disclosure;
mod driver;
pub mod host_quote;
pub mod protocol;
mod request;
