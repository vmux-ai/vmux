#![allow(clippy::type_complexity)]

pub use cli::McpCliPlugin;
pub use disclosure::ToolDisclosureMode;

pub(crate) struct Feature;

impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("feature.ron");
}

mod cli;
pub mod disclosure;
mod driver;
pub mod host_quote;
pub mod protocol;
mod request;
