#![cfg_attr(ui, allow(non_snake_case))]

#[cfg(all(host, feature = "host"))]
pub use host::{
    ActiveAnnotationSpace, AnnotationPlugin, AnnotationToolPlugin, AnnotationViewportInset,
};
#[cfg(ui)]
pub use ui::{AnnotationOverlay, AnnotationTray};

#[cfg(all(host, feature = "host"))]
mod host;
#[cfg(ui)]
pub mod ui;

#[cfg(all(host, feature = "host"))]
pub(crate) struct Feature;

#[cfg(all(host, feature = "host"))]
impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("feature.ron");
}
