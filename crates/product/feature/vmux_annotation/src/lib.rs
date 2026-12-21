#![cfg_attr(feature = "ui", allow(non_snake_case))]

#[cfg(all(feature = "host", not(target_os = "ios"), not(target_os = "unknown")))]
pub use host::{
    ActiveAnnotationSpace, AnnotationPlugin, AnnotationToolPlugin, AnnotationViewportInset,
};
#[cfg(feature = "ui")]
pub use ui::{AnnotationOverlay, AnnotationTray};

#[cfg(all(feature = "host", not(target_os = "ios"), not(target_os = "unknown")))]
mod host;
#[cfg(feature = "ui")]
pub mod ui;

#[cfg(all(feature = "host", not(target_os = "ios"), not(target_os = "unknown")))]
pub(crate) struct Feature;

#[cfg(all(feature = "host", not(target_os = "ios"), not(target_os = "unknown")))]
impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("feature.ron");
}
