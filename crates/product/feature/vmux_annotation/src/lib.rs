#![cfg_attr(feature = "ui", allow(non_snake_case))]

#[cfg(feature = "host")]
pub use host::{
    ActiveAnnotationSpace, AnnotationPlugin, AnnotationToolPlugin, AnnotationViewportInset,
};
#[cfg(feature = "ui")]
pub use ui::{AnnotationOverlay, AnnotationTray};

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "host")]
pub(crate) struct Feature;

#[cfg(feature = "host")]
impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("feature.ron");
}
